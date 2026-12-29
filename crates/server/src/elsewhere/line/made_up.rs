//! Encryption in front of made-up sites on this computer, with certificates made for the test.

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, date_time_ymd};
use rustls::{
    ConnectionTrafficSecrets, ContentType, ProtocolVersion, ServerConfig, ServerConnection, SupportedCipherSuite,
    SupportedProtocolVersion,
    crypto::cipher::OutboundPlainMessage,
    pki_types::{CertificateDer, PrivateKeyDer},
};
use std::{
    io::{Read, Write},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncWriteExt, copy, split},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
};
use tokio_rustls::{LazyConfigAcceptor, rustls::server::Acceptor};

struct Authority {
    issuer: Issuer<'static, KeyPair>,
    certificate: CertificateDer<'static>,
}

impl Authority {
    fn new(name: &str) -> Self {
        let mut params = CertificateParams::new(Vec::new()).expect("no names");
        // Else a stranger would pass for the other with a bad signature.
        params.distinguished_name.push(DnType::CommonName, name);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().expect("a key");
        let certificate = params.self_signed(&key).expect("signed").der().clone();
        Self { issuer: Issuer::new(params, key), certificate }
    }
}

/// The only one that a test trusts.
static AUTHORITY: LazyLock<Authority> = LazyLock::new(|| Authority::new("Trusted"));

pub fn authority() -> CertificateDer<'static> {
    AUTHORITY.certificate.clone()
}

/// What it shows for its name.
#[derive(Clone)]
pub struct Shows {
    /// Or an IP address.
    pub name: String,
    /// From the beginning of one to the beginning of the other.
    pub years: (i32, i32),
    /// Signed by somebody whom nobody knows.
    pub by_a_stranger: bool,
    /// Hangs up as many do, without saying that this was all.
    pub no_goodbye: bool,
    pub versions: Vec<&'static SupportedProtocolVersion>,
}

impl Shows {
    pub fn good_for(name: &str) -> Self {
        Self {
            name: name.into(),
            years: (2001, 3001),
            by_a_stranger: false,
            no_goodbye: false,
            versions: rustls::ALL_VERSIONS.to_vec(),
        }
    }

    fn config(&self) -> ServerConfig {
        let mut params = CertificateParams::new(vec![self.name.clone()]).expect("a name");
        (params.not_before, params.not_after) = (date_time_ymd(self.years.0, 1, 1), date_time_ymd(self.years.1, 1, 1));
        let key = KeyPair::generate().expect("a key");
        let stranger = self.by_a_stranger.then(|| Authority::new("Stranger"));
        let signed = params.signed_by(&key, &stranger.as_ref().unwrap_or(&AUTHORITY).issuer).expect("signed");
        let key = PrivateKeyDer::try_from(key.serialize_der()).expect("a key");
        ServerConfig::builder_with_provider(super::tls::cipher())
            .with_protocol_versions(&self.versions)
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(vec![signed.der().clone()], key)
            .expect("fits")
    }
}

/// Stands before a plain site on this computer, as a proxy does. Gone when dropped.
pub struct Front {
    pub port: u16,
    /// The name that each asked for.
    asked_for: Arc<Mutex<Vec<Option<String>>>>,
    door: JoinHandle<()>,
}

impl Front {
    pub async fn open(site: u16, shows: Shows) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let (config, asked_for) = (Arc::new(shows.config()), Arc::new(Mutex::new(Vec::new())));
        let (asked, no_goodbye) = (asked_for.clone(), shows.no_goodbye);
        let door = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (config, asked) = (config.clone(), asked.clone());
                tokio::spawn(async move {
                    let hello = LazyConfigAcceptor::new(Acceptor::default(), stream).await?;
                    crate::lock(&asked).push(hello.client_hello().server_name().map(Into::into));
                    let mut inside = hello.into_stream(config).await?;
                    let mut plain = TcpStream::connect(("127.0.0.1", site)).await?;
                    {
                        let ((mut from, mut to), (mut site, mut asks)) = (split(&mut inside), plain.split());
                        // Neither says goodbye at its end.
                        let _ = tokio::select! {
                            done = copy(&mut from, &mut asks) => done,
                            done = copy(&mut site, &mut to) => done,
                        };
                    }
                    if no_goodbye { Ok(()) } else { inside.shutdown().await }
                });
            }
        });
        Self { port, asked_for, door }
    }

    pub fn asked_for(&self) -> Vec<Option<String>> {
        crate::lock(&self.asked_for).clone()
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        self.door.abort();
    }
}

/// A site whose TLS records hold one byte each and 16 kB of nothing. It is given what it was
/// asked and says what to answer, and what to say after that for ever. Its port, and how much
/// went over the line.
pub fn padded(answer: impl FnOnce(&str) -> (String, Vec<u8>) + Send + 'static) -> (u16, Arc<AtomicUsize>) {
    let there = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = there.local_addr().expect("an address").port();
    let mut config = Shows { versions: vec![&rustls::version::TLS13], ..Shows::good_for("127.0.0.1") }.config();
    (config.enable_secret_extraction, config.send_tls13_tickets) = (true, 0);
    let sent = Arc::new(AtomicUsize::new(0));
    let count = sent.clone();
    std::thread::spawn(move || {
        let (mut line, _) = there.accept().expect("somebody");
        let mut tls = ServerConnection::new(Arc::new(config)).expect("a server");
        let mut asked = Vec::new();
        while !asked.ends_with(b"\r\n\r\n") {
            let mut piece = [0; 2048];
            let n = rustls::Stream::new(&mut tls, &mut line).read(&mut piece).expect("a request");
            asked.extend_from_slice(&piece[..n]);
        }
        let (head, more) = answer(&String::from_utf8(asked).expect("text"));
        rustls::Stream::new(&mut tls, &mut line).write_all(head.as_bytes()).expect("sent");
        let Some(SupportedCipherSuite::Tls13(suite)) = tls.negotiated_cipher_suite() else { panic!("1.3") };
        let (mut number, secrets) = tls.dangerous_extract_secrets().expect("secrets").tx;
        let (ConnectionTrafficSecrets::Aes128Gcm { key, iv }
        | ConnectionTrafficSecrets::Aes256Gcm { key, iv }
        | ConnectionTrafficSecrets::Chacha20Poly1305 { key, iv }) = secrets
        else {
            panic!("another")
        };
        let mut encrypter = suite.aead_alg.encrypter(key, iv);
        // Until they hang up.
        let _: Option<()> = more.iter().cycle().try_for_each(|byte| {
            let mut inside = vec![0; 16_000];
            (inside[0], inside[1]) = (*byte, 0x17);
            let record = OutboundPlainMessage {
                typ: ContentType::Unknown(0),
                version: ProtocolVersion::TLSv1_2,
                payload: inside.as_slice().into(),
            };
            let record = encrypter.encrypt(record, number).expect("encrypted").encode();
            number += 1;
            line.write_all(&record).ok()?;
            count.fetch_add(record.len(), Ordering::Relaxed);
            Some(())
        });
    });
    (port, sent)
}
