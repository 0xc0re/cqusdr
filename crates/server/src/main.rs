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
    serving,
};
use std::{net::SocketAddr, path::Path, process::ExitCode, sync::Arc, time::Duration};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    if std::env::args().skip(1).any(|a| a == "--version") {
        println!("cqusdr {VERSION}");
        return ExitCode::SUCCESS;
    }
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{}", cq_server::args::HELP);
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("cqusdr: {e}\n\n{}", cq_server::args::HELP);
            return ExitCode::from(2);
        }
    };
    if let Source::NewOwnerKey | Source::NewPersonKey(_) = &args.source {
        return new_key(&args);
    }
    tracing_subscriber::fmt().with_writer(std::io::stderr).init();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args) -> anyhow::Result<()> {
    match &args.source {
        Source::Backup(file) => return backup::write(&args.data, file, args.overwrite),
        Source::Restore(file) => return backup::restore(file, &args.data, args.overwrite),
        _ => {}
    }
    tracing::info!("cqusdr {VERSION}");
    let _ours = files::claim(&args.data)?;
    let config = Config::load(&args.data)?;
    if matches!(args.source, Source::RtlTcp { .. }) {
        Radios::prepare_for_stick(&args.data)?;
    }
    let radios = Radios::open(&args.data, &config)?;
    if let Source::Import(file) = &args.source {
        return import(file, &radios, &args.data);
    }
    let parts = connect::build(&args, &config)?;
    let hub = Hub::start(config, parts, &args.data)?;

    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(listen(args.listen, hub.clone(), &args.data))?;
    runtime.shutdown_timeout(Duration::from_secs(2));
    hub.stop_engine();
    hub.stop_programs();
    hub.close_gallery();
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

async fn listen(at: SocketAddr, hub: Arc<Hub>, data: &Path) -> anyhow::Result<()> {
    // Before anyone is told what this station can do.
    tokio::task::spawn_blocking(cq_decoders::voice::look).await?;
    let socket = tokio::net::TcpListener::bind(at).await.with_context(|| format!("cannot listen on {at}"))?;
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
            resting.look_for_new_keys();
        }
    });
    serving::serve(socket, hub, asked_to_stop()).await;
    clock.abort();
    Ok(())
}

async fn asked_to_stop() {
    use tokio::signal::unix::{SignalKind, signal};
    let interrupt = tokio::signal::ctrl_c();
    match signal(SignalKind::terminate()) {
        Ok(mut terminate) => {
            tokio::select! { _ = interrupt => {}, _ = terminate.recv() => {} }
        }
        Err(_) => drop(interrupt.await),
    }
}
