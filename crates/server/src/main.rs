//! The cqusdr server.

use anyhow::Context;
use cq_server::{
    args::{Args, Source},
    auth, backup,
    config::Config,
    connect, files,
    hub::Hub,
    links, openwebrx,
    radios::Radios,
    serving, updates,
};
use std::{io::Write, net::SocketAddr, path::Path, process::ExitCode, sync::Arc, time::Duration};
use tracing_subscriber::{
    filter::{LevelFilter, Targets},
    layer::SubscriberExt,
    util::SubscriberInitExt,
};

fn main() -> ExitCode {
    if std::env::args().skip(1).any(|a| a == "--version") {
        println!("{}", updates::described());
        return ExitCode::SUCCESS;
    }
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{}", cq_server::args::HELP);
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            // All of the help would push the reason off the screen.
            eprintln!("cqusdr: {e}\n`cqusdr --help` lists all options.");
            return ExitCode::from(2);
        }
    };
    if args.check {
        return check(&args);
    }
    if let Source::NewOwnerKey | Source::NewPersonKey(_) = &args.source {
        return new_key(&args);
    }
    log(args.debug);
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

fn check(args: &Args) -> ExitCode {
    let report = cq_server::check::run(args);
    // Nobody may be reading any more, as behind a pipe.
    let _ = write!(std::io::stdout(), "{report}");
    if report.is_wrong() { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn log(debug: bool) {
    let lines = tracing_subscriber::fmt::layer().with_writer(std::io::stderr);
    tracing_subscriber::registry().with(lines).with(logged(debug)).init();
}

/// Only our own debug lines: those of libraries could tell what is sent where.
fn logged(debug: bool) -> Targets {
    let ours = if debug { LevelFilter::DEBUG } else { LevelFilter::INFO };
    Targets::new().with_default(LevelFilter::INFO).with_target("cq_server", ours)
}

fn run(args: Args) -> anyhow::Result<()> {
    match &args.source {
        Source::Backup(file) => return backup::write(&args.data, file, args.overwrite),
        Source::Restore(file) => return backup::restore(file, &args.data, args.overwrite),
        _ => {}
    }
    tracing::info!("{}", updates::described());
    let _ours = files::claim(&args.data)?;
    let arrived = updates::arrive(&args.data, updates::VERSION)?;
    if let Some(said) = updates::fewer_programs(&arrived, updates::ready_made()) {
        tracing::warn!("{said}");
    }
    let config = Config::load(&args.data)?;
    if let Some(kind) = args.first_radio() {
        Radios::prepare(&args.data, kind)?;
    }
    let radios = Radios::open(&args.data, &config)?;
    if let Source::Import(file) = &args.source {
        return import(file, &radios, &args.data);
    }
    let parts = connect::build(&args, &config)?;
    let runtime = tokio::runtime::Runtime::new()?;
    // Before a radio's program is started, which has to be told to end.
    let stop = {
        let _inside = runtime.enter();
        asked_to_stop()?
    };
    let hub = Hub::start(config, parts, &args.data)?;

    let served = runtime.block_on(listen(args.listen, hub.clone(), &args.data, stop));
    runtime.shutdown_timeout(Duration::from_secs(2));
    hub.stop_engine();
    hub.stop_programs();
    hub.close_gallery();
    served?;
    tracing::info!("stopped");
    Ok(())
}

/// Says the new key, and nothing else that could be mistaken for one.
fn new_key(args: &Args) -> ExitCode {
    let made = match &args.source {
        Source::NewPersonKey(name) => auth::new_person_key(&args.data, name).map(|key| (key, Vec::new())),
        _ => auth::new_owner_key(&args.data),
    };
    match made {
        Ok((key, others)) => {
            println!("{key}");
            eprintln!("The old one no longer works, and whoever used it is signed out within half a minute.");
            if !others.is_empty() {
                eprintln!("These people are owners too, with pass-phrases of their own: {}", others.join(", "));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cqusdr: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn import(file: &Path, radios: &Radios, data: &Path) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
    let import = openwebrx::import(&text, radios).map_err(anyhow::Error::msg)?;
    import.radios.save(data)?;
    println!("{}", import.notes.join("\n"));
    Ok(())
}

async fn listen(at: SocketAddr, hub: Arc<Hub>, data: &Path, stop: impl Future<Output = ()>) -> anyhow::Result<()> {
    let mut stop = std::pin::pin!(stop);
    // Before anyone is told what this station can do.
    tokio::select! {
        looked = tokio::task::spawn_blocking(cq_decoders::voice::look) => looked?,
        () = &mut stop => return Ok(()),
    }
    let socket = tokio::net::TcpListener::bind(at).await.map_err(|e| anyhow::anyhow!(cannot_listen(at, &e)))?;
    tracing::info!("listening on http://{}", socket.local_addr()?);
    links::listen(&hub).await;
    if hub.tuners().iter().all(|t| t.trouble().is_some()) {
        tracing::info!(
            "to set up a radio, open the page there and sign in with the key in {}",
            data.join("owner-key").display()
        );
    }
    let resting = hub.clone();
    let clock = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            resting.rest();
            resting.mind_programs();
            let hub = resting.clone();
            let _ = tokio::task::spawn_blocking(move || hub.look_for_new_keys()).await;
        }
    });
    serving::serve(socket, hub, stop).await;
    clock.abort();
    Ok(())
}

/// Why not, and what to do about it.
fn cannot_listen(at: SocketAddr, e: &std::io::Error) -> String {
    use std::io::ErrorKind::{AddrInUse, AddrNotAvailable, PermissionDenied};
    let todo = match e.kind() {
        AddrInUse => {
            ". Another program has that port, perhaps a second cqusdr. Stop it, or choose another port with --listen"
        }
        PermissionDenied if at.port() < 1024 => {
            ". Ports below 1024 are for root only. Choose a higher one with --listen, and put a proxy in front"
        }
        AddrNotAvailable => ". This computer doesn't have that address. `ip address` lists those it has",
        _ => "",
    };
    format!("cannot listen on {at}: {e}{todo}")
}

/// Listens from now on, also while nobody waits for it yet.
fn asked_to_stop() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let (mut interrupt, mut terminate) = (signal(SignalKind::interrupt())?, signal(SignalKind::terminate())?);
    Ok(async move {
        tokio::select! { _ = interrupt.recv() => {}, _ = terminate.recv() => {} }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing::Level;

    #[test]
    fn who_cannot_listen_is_told_what_to_do() {
        let first = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let at = first.local_addr().expect("bound");
        let said = |at| cannot_listen(at, &std::net::TcpListener::bind(at).expect_err("taken"));
        assert!(said(at).contains("(os error 98). Another program has that port"), "{}", said(at));
        // Nobody's address: it is kept for documents.
        let elsewhere = SocketAddr::from(([192, 0, 2, 1], 8095));
        assert!(said(elsewhere).contains("doesn't have that address"), "{}", said(elsewhere));
        let no = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(cannot_listen(SocketAddr::from(([0, 0, 0, 0], 80)), &no).contains("below 1024"));
        assert!(!cannot_listen(at, &no).contains("below 1024"));
    }

    #[test]
    fn debug_lines_are_only_ours_and_only_if_asked_for() {
        let kiwi = "cq_server::elsewhere::kiwi";
        assert!(logged(true).would_enable(kiwi, &Level::DEBUG) && !logged(false).would_enable(kiwi, &Level::DEBUG));
        for debug in [true, false] {
            assert!(
                logged(debug).would_enable(kiwi, &Level::INFO) && logged(debug).would_enable("cqusdr", &Level::INFO)
            );
            assert!(!logged(debug).would_enable("tungstenite", &Level::DEBUG));
        }
    }
}
