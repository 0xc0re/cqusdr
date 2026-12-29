//! Encryption, for addresses that begin with https. A certificate has to be good for the name
//! and signed by somebody whom this computer trusts. There is no way around that.

use super::{
    super::{Flaw, Refusal},
    Io, Stream,
};
use rustls::{
    CertificateError, ClientConfig, Error, RootCertStore,
    client::Resumption,
    crypto::{CryptoProvider, ring},
    pki_types::{CertificateDer, ServerName},
};
use std::sync::Arc;
use tokio_rustls::TlsConnector;

/// Whom this computer trusts to sign certificates.
pub type Trust = Arc<ClientConfig>;

const NOBODY: &str = "No CA certificates on this computer, so TLS can't be checked. Install ca-certificates.";

/// Asked before anybody is connected to. Reads the certificates of this computer the first time.
#[cfg(not(test))]
pub async fn trust() -> Result<Trust, Refusal> {
    static TRUST: tokio::sync::OnceCell<Trust> = tokio::sync::OnceCell::const_new();
    TRUST.get_or_try_init(system).await.cloned()
}

/// No test trusts anybody but the one it made up.
#[cfg(test)]
pub async fn trust() -> Result<Trust, Refusal> {
    trusting([super::made_up::authority()])
}

#[cfg_attr(test, allow(dead_code))]
async fn system() -> Result<Trust, Refusal> {
    let found = tokio::task::spawn_blocking(rustls_native_certs::load_native_certs).await;
    let trust = trusting(found.map(|found| found.certs).unwrap_or_default());
    if trust.is_err() {
        tracing::warn!("no CA certificates found, so nothing at an https address can be used: install ca-certificates");
    }
    trust
}

#[allow(deprecated, reason = "it lacks only keys for an age of quantum computers, and the others need cmake")]
pub(super) fn cipher() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}

/// Leaves out those that can't be read. Fails if none is left.
fn trusting(authorities: impl IntoIterator<Item = CertificateDer<'static>>) -> Result<Trust, Refusal> {
    let mut roots = RootCertStore::empty();
    if roots.add_parsable_certificates(authorities).0 == 0 {
        return Err(Refusal::Address(NOBODY.into()));
    }
    let config = ClientConfig::builder_with_provider(cipher());
    // TLS 1.2 and 1.3.
    let config = config.with_safe_default_protocol_versions().map_err(|_| Refusal::Stranger)?;
    let mut config = config.with_root_certificates(roots).with_no_client_auth();
    // Nothing is kept of a site from one visit to the next.
    config.resumption = Resumption::disabled();
    Ok(Arc::new(config))
}

/// `host` is whose certificate it has to be. The caller limits the time.
pub async fn wrap(stream: impl Io + 'static, host: &str, trust: Trust) -> Result<Stream, Refusal> {
    let name = ServerName::try_from(host.to_owned()).map_err(|_| Refusal::Stranger)?;
    match TlsConnector::from(trust).connect(name, stream).await {
        Ok(stream) => Ok(Box::new(stream)),
        Err(e) => Err(match e.get_ref().and_then(|e| e.downcast_ref()) {
            Some(Error::InvalidCertificate(why)) => Refusal::Certificate(flaw(why)),
            _ => Refusal::Stranger,
        }),
    }
}

fn flaw(why: &CertificateError) -> Flaw {
    match why {
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => Flaw::Expired,
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => Flaw::NotYetValid,
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => Flaw::OtherName,
        CertificateError::UnknownIssuer => Flaw::UnknownIssuer,
        _ => Flaw::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::made_up::{Front, Shows, authority},
        *,
    };
    use rustls::{SupportedProtocolVersion, version};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };

    const NAME: &str = "hill.receiver.example";

    async fn wrapped(port: u16, host: &str) -> Result<Stream, Refusal> {
        let stream = TcpStream::connect(("127.0.0.1", port)).await.expect("there");
        wrap(stream, host, trust().await.expect("made up")).await
    }

    /// A site that sends back what it hears.
    async fn echo() -> u16 {
        let there = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = there.local_addr().expect("an address").port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = there.accept().await {
                tokio::spawn(async move {
                    let (mut from, mut to) = stream.split();
                    let _ = tokio::io::copy(&mut from, &mut to).await;
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn a_good_certificate_lets_us_talk_in_both_versions() {
        let both: [&'static SupportedProtocolVersion; 2] = [&version::TLS12, &version::TLS13];
        for only in both {
            let front = Front::open(echo().await, Shows { versions: vec![only], ..Shows::good_for(NAME) }).await;
            let mut stream = wrapped(front.port, NAME).await.expect("good");
            stream.write_all(b"hello").await.expect("sent");
            stream.flush().await.expect("sent");
            let mut back = [0; 5];
            stream.read_exact(&mut back).await.expect("back");
            assert_eq!((&back, front.asked_for()), (b"hello", vec![Some(NAME.into())]));
        }
    }

    #[tokio::test]
    async fn a_bare_address_is_checked_and_not_said() {
        let front = Front::open(echo().await, Shows::good_for("127.0.0.1")).await;
        assert!(wrapped(front.port, "127.0.0.1").await.is_ok());
        assert_eq!(front.asked_for(), [None]);
        assert_eq!(wrapped(front.port, NAME).await.err(), Some(Refusal::Certificate(Flaw::OtherName)));
    }

    #[tokio::test]
    async fn a_certificate_with_a_flaw_is_refused_for_what_it_is() {
        let good = || Shows::good_for(NAME);
        for (shows, want) in [
            (Shows { years: (2001, 2002), ..good() }, Flaw::Expired),
            (Shows { years: (3001, 3002), ..good() }, Flaw::NotYetValid),
            (Shows::good_for("lake.receiver.example"), Flaw::OtherName),
            (Shows::good_for("receiver.example"), Flaw::OtherName),
            (Shows { by_a_stranger: true, ..good() }, Flaw::UnknownIssuer),
        ] {
            let front = Front::open(echo().await, shows).await;
            assert_eq!(wrapped(front.port, NAME).await.err(), Some(Refusal::Certificate(want)));
        }
        let front = Front::open(echo().await, Shows::good_for("*.receiver.example")).await;
        assert!(wrapped(front.port, NAME).await.is_ok());
    }

    #[tokio::test]
    async fn whatever_else_answers_is_a_stranger() {
        let there = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = there.local_addr().expect("an address").port();
        let garbled = [&[0x16, 3, 3, 0xff, 0xff][..], &[7; 70_000]].concat();
        // Plain http, nonsense that begins like TLS, and nothing.
        let answers = [b"HTTP/1.1 400 Bad\r\n\r\n".to_vec(), garbled, vec![0; 100_000], Vec::new()];
        for answer in answers {
            let (came, _) = tokio::join!(wrapped(port, NAME), async {
                let (mut stream, _) = there.accept().await.expect("somebody");
                let _ = stream.read(&mut [0; 4096]).await;
                let _ = stream.write_all(&answer).await;
            });
            assert_eq!(came.err(), Some(Refusal::Stranger));
        }
    }

    #[test]
    fn without_anybody_to_trust_it_says_what_to_install() {
        for none in [vec![], vec![CertificateDer::from(vec![1, 2, 3])]] {
            let said = trusting(none).err();
            assert!(matches!(&said, Some(Refusal::Address(why)) if why.contains("ca-certificates")), "{said:?}");
        }
        assert!(trusting([CertificateDer::from(vec![1]), authority()]).is_ok(), "one bad one spoils nothing");
    }
}
