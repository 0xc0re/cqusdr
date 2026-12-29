//! All kinds of receivers elsewhere beside each other. Each place says of which it is.

use super::{
    Claim, Events, Refusal, Remote, Remotes, Tuning,
    bands::Span,
    kiwi::KiwiSdr,
    list::{Kind, Place},
    owrx::OpenWebRx,
};
use futures_util::future::BoxFuture;
use std::sync::Arc;
use tokio::runtime::Handle;

pub struct Kinds {
    owrx: Arc<dyn Remotes>,
    kiwi: Arc<dyn Remotes>,
}

impl Kinds {
    /// For a station that hears a real antenna.
    pub fn remotes() -> Arc<dyn Remotes> {
        Arc::new(Self { owrx: OpenWebRx::remotes(), kiwi: KiwiSdr::remotes() })
    }

    /// Connects to made-up sites on this computer, whatever host a place has.
    #[cfg(test)]
    pub fn here() -> Arc<dyn Remotes> {
        Arc::new(Self { owrx: OpenWebRx::here(), kiwi: KiwiSdr::here() })
    }

    fn of(&self, place: &Place) -> &dyn Remotes {
        match place.kind {
            Kind::OpenWebRx => &*self.owrx,
            Kind::KiwiSdr => &*self.kiwi,
        }
    }
}

impl Remotes for Kinds {
    fn connect(&self, runtime: &Handle, place: &Place, tuning: Tuning, events: Events) -> Box<dyn Remote> {
        self.of(place).connect(runtime, place, tuning, events)
    }

    fn connect_claiming(
        &self,
        runtime: &Handle,
        place: &Place,
        tuning: Tuning,
        claim: Claim,
        events: Events,
    ) -> Box<dyn Remote> {
        self.of(place).connect_claiming(runtime, place, tuning, claim, events)
    }

    fn bands(&self, place: &Place, claim: Claim) -> BoxFuture<'static, Result<Vec<Span>, Refusal>> {
        self.of(place).bands(place, claim)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elsewhere::stand_in::Places;
    use cq_proto::Mode;

    #[tokio::test]
    async fn each_place_is_asked_by_its_own_kind() {
        let (owrx, kiwi) = (Arc::new(Places::default()), Arc::new(Places::default()));
        let kinds = Kinds { owrx: owrx.clone(), kiwi: kiwi.clone() };
        let tuning = Tuning { freq_hz: 7_200_000.0, mode: Mode::Lsb, low_hz: -2800.0, high_hz: -100.0 };
        for (kind, visits) in [(Kind::OpenWebRx, (1, 0)), (Kind::KiwiSdr, (1, 1))] {
            let (id, name, host) = ("one".into(), "One".into(), "receiver.example".to_string());
            let place = Place { id, name, kind, host: host.clone(), port: 8073, secure: false };
            let free: Claim = Box::new(|_| Ok(()));
            drop(kinds.connect_claiming(&Handle::current(), &place, tuning, free, Box::new(|_| {})));
            assert_eq!((owrx.visits(&host), kiwi.visits(&host)), visits, "{kind:?}");
        }
    }
}
