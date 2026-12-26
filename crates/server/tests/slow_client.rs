//! A listener who takes nothing must not slow the engine or anyone else.

use cq_proto::{
    Mode, Role, RxSpec,
    frame::{Header, Kind},
};
use cq_server::{
    bands::{Bands, News},
    desk::Opening,
    engine::{Bench, Command, Engine, Kind as EngineKind, Workshop},
    limits::{Slots, Who},
    outbox::{Item, Outbox},
    parts::{
        Radio,
        stand_in::{self, SimRadio},
    },
    radios::Radios,
    view::View,
};
use std::{sync::Arc, time::Duration};
use tokio::time::{Instant, timeout_at};

#[tokio::test]
async fn others_hear_every_frame() {
    let radio = SimRadio::tones(3_750_000.0, 96_000, &[1000.0], Duration::from_secs(60));
    let bands = Arc::new(Bands::new(Radios::default().running().bands(), radio.epoch(), News::default()));
    let radio = Arc::new(radio);
    let shop = Workshop {
        reports: cq_server::reports::Reports::new(Default::default(), Default::default(), false),
        parts: Arc::new(stand_in::several(vec![("", radio.clone())])),
        decoder_slots: Slots::new(1, 1),
        gallery: Default::default(),
        voices: Default::default(),
        names: Default::default(),
        heard: Default::default(),
        keeping: Default::default(),
    };
    let bench = Bench { decoder_slots: shop.decoder_slots.on(1), radio, shop: Arc::new(shop) };
    let kind = EngineKind::Live { bands, memory: Default::default(), background: vec![] };
    let (engine, thread) = Engine::start(bench, kind).expect("engine");

    let (stuck, good) = (Arc::new(Outbox::new(Role::Visitor)), Arc::new(Outbox::new(Role::Visitor)));
    let view = View::new(3_700_000.0, 3_800_000.0, 4096);
    for (who, out, receivers) in [(1, &stuck, 6), (2, &good, 1)] {
        let tap = out.new_tap();
        engine.send(Command::Join { who, tap: tap.clone(), view });
        for rx in 0..receivers {
            let spec = RxSpec::new(3_750_000.0 + f64::from(rx) * 100.0, Mode::Usb);
            engine.send(Command::Open(Opening {
                who,
                rx,
                stream: rx,
                spec,
                decoder: None,
                tap: tap.clone(),
                payer: Who::Server,
            }));
        }
    }

    let end = Instant::now() + Duration::from_secs(4);
    let mut starts = Vec::new();
    while let Ok(item) = timeout_at(end, good.next()).await {
        if let Item::Frame(frame) = item {
            let header = Header::read(&frame).expect("header");
            if header.kind == Kind::Audio {
                starts.push(header.at.sample);
            }
        }
    }
    assert!(stuck.dropped() > 100, "the stuck listener lost {}", stuck.dropped());
    assert_eq!((good.dropped(), engine.skipped()), (0, 0));
    assert!(starts.len() >= 90, "{} frames", starts.len());
    assert!(starts.windows(2).all(|w| w[1] - w[0] == 3840));
    engine.send(Command::Stop);
    thread.join().expect("engine ends cleanly");
}
