//! `sotyware-server`: run the account service, or back up / restore its
//! database. Configuration through environment variables (no secret is ever
//! passed on the command line):
//!
//! - `SOTYWARE_SERVER_DB`: database file (default `sotyware-server.sqlite3`)
//! - `SOTYWARE_SERVER_ADDR`: listen address (default `127.0.0.1:8787`; TLS
//!   is terminated by a reverse proxy in front, see docs/development/server.md)
//! - `SOTYWARE_SERVER_TRUST_PROXY=1`: client addresses from `X-Forwarded-For`
//! - `SOTYWARE_SERVER_TLS_DIR`: serve TLS itself with a certificate made and
//!   kept there (ADR-080), instead of behind a proxy
//! - `SOTYWARE_SERVER_ADMIN_EMAIL`: the account that may update the service
//!   from the app; `SOTYWARE_SERVER_RELEASES_DIR`: where updates are kept
//! - `SOTYWARE_SERVER_BACKUP_DIR`: a copy of the database there every day
//! - `SOTYWARE_SMTP_HOST`, `_PORT`, `_SECURITY`, `_USERNAME`, `_PASSWORD`
//!   and `SOTYWARE_MAIL_FROM`: the mail relay (`mail::SmtpConfig`); without
//!   a host, mails stay in the outbox
//!
//! Commands: `serve` (default), `supervise` (the NAS container: runs the
//! newest installed release), `health`, `fingerprint`, `backup <file>`,
//! `restore <file>` (`-`: from standard input),
//! `send-test-mail <address>` (checks the relay settings),
//! `outbox` (development only: prints queued mails, which contain codes).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sotyware_server::release::{self, Store};
use sotyware_server::supervise::{EXIT_UPDATED, SUPERVISED, Supervisor};
use sotyware_server::tls::{self, Identity};
use sotyware_server::{AppState, Config, db, mail, now_ms, security, serve as serving, version};

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn address() -> Result<SocketAddr, String> {
    env("SOTYWARE_SERVER_ADDR")
        .unwrap_or_else(|| "127.0.0.1:8787".into())
        .parse()
        .map_err(|e| format!("SOTYWARE_SERVER_ADDR: {e}"))
}

fn identity() -> Result<Option<Identity>, String> {
    env("SOTYWARE_SERVER_TLS_DIR")
        .map(|d| Identity::load_or_create(Path::new(&d)))
        .transpose()
}

fn store() -> Option<Store> {
    Some(Store {
        dir: env("SOTYWARE_SERVER_RELEASES_DIR")?.into(),
        key: release::production_key()?,
    })
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Runtime::new().map_err(|e| e.to_string())
}

/// Restores from a file, or with `-` from standard input (the container
/// has no folder to share a file with).
fn restore(from: &str, db_path: &Path) -> Result<(), String> {
    if from != "-" {
        return db::restore(Path::new(from), db_path, now_ms());
    }
    let received = db_path.with_extension("received");
    let _ = std::fs::remove_file(&received);
    let result = std::fs::File::create(&received)
        .and_then(|mut f| std::io::copy(&mut std::io::stdin().lock(), &mut f))
        .map_err(|e| format!("cannot receive the backup: {e}"))
        .and_then(|bytes| match bytes {
            0 => Err("no backup arrived on standard input".into()),
            _ => db::restore(&received, db_path, now_ms()),
        });
    let _ = std::fs::remove_file(&received);
    result
}

fn supervise(db_path: PathBuf) -> Result<i32, String> {
    let supervisor = Supervisor {
        store: store().ok_or("SOTYWARE_SERVER_RELEASES_DIR is not set")?,
        db: db_path,
        backups: env("SOTYWARE_SERVER_BACKUP_DIR")
            .ok_or("SOTYWARE_SERVER_BACKUP_DIR is not set")?
            .into(),
        base: (
            std::env::current_exe().map_err(|e| e.to_string())?,
            version(),
        ),
        port: address()?.port(),
        identity: identity()?,
        trial: Duration::from_secs(60),
    };
    release::private_dir(&supervisor.store.dir)?;
    runtime()?.block_on(supervisor.run(serving::asked_to_stop()))
}

fn health() -> Result<(), String> {
    let (port, identity) = (address()?.port(), identity()?);
    if runtime()?.block_on(tls::healthy(port, identity.as_ref())) {
        println!("ok");
        Ok(())
    } else {
        Err("the service does not answer".into())
    }
}

fn main() {
    let db_path = PathBuf::from(
        std::env::var("SOTYWARE_SERVER_DB").unwrap_or_else(|_| "sotyware-server.sqlite3".into()),
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None | Some("serve") => match serve(db_path) {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(e) => Err(e),
        },
        Some("supervise") => match supervise(db_path) {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(e) => Err(e),
        },
        Some("health") => health(),
        Some("fingerprint") => identity().and_then(|i| {
            println!(
                "{}",
                i.ok_or("SOTYWARE_SERVER_TLS_DIR is not set")?
                    .fingerprint_text()
            );
            Ok(())
        }),
        Some("backup") => args
            .get(1)
            .ok_or_else(|| "usage: backup <file>".to_owned())
            .and_then(|to| {
                let conn = db::open(&db_path)?;
                db::backup(&conn, std::path::Path::new(to))?;
                println!("backed up to {to}");
                Ok(())
            }),
        Some("restore") => args
            .get(1)
            .ok_or_else(|| "usage: restore <file> (with the service stopped)".to_owned())
            .and_then(|from| {
                restore(from, &db_path)?;
                db::open(&db_path)?;
                println!("restored {from} to {}", db_path.display());
                Ok(())
            }),
        // The deploy script runs it before stopping the service: the new
        // binary starts on this host (ADR-061).
        Some("version") => {
            println!("sotyware-server {}", version());
            Ok(())
        }
        Some("send-test-mail") => args
            .get(1)
            .ok_or_else(|| "usage: send-test-mail <address>".to_owned())
            .and_then(|to| send_test_mail(to)),
        Some("outbox") => db::open(&db_path).and_then(|conn| {
            for (to, subject, body) in db::outbox(&conn).map_err(|e| e.to_string())? {
                println!("To: {to}\nSubject: {subject}\n\n{body}\n---");
            }
            Ok(())
        }),
        Some(other) => Err(format!("unknown command '{other}'")),
    };
    if let Err(e) = result {
        eprintln!("sotyware-server: {e}");
        std::process::exit(1);
    }
}

fn smtp_config() -> Result<Option<mail::SmtpConfig>, String> {
    mail::SmtpConfig::from_env(|name| std::env::var(name).ok())
}

fn send_test_mail(to: &str) -> Result<(), String> {
    let config = smtp_config()?.ok_or("SOTYWARE_SMTP_HOST is not set")?;
    let mailer = mail::Mailer::new(&config)?;
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    rt.block_on(mailer.send_test(to))
        .map_err(|e| format!("the relay did not accept the test mail: {e}"))?;
    println!(
        "the relay {}:{} accepted the test mail; check the inbox (and the spam folder) of {to}",
        config.host, config.port
    );
    Ok(())
}

/// Serves until it is asked to stop (0) or an update was installed
/// ([`EXIT_UPDATED`]).
fn serve(db_path: PathBuf) -> Result<i32, String> {
    let mailer = match smtp_config()? {
        Some(config) => {
            eprintln!(
                "sotyware-server: mail delivery through {}:{} ({:?})",
                config.host, config.port, config.security
            );
            Some(mail::Mailer::new(&config)?)
        }
        None => {
            eprintln!(
                "sotyware-server: mail delivery is off (no SOTYWARE_SMTP_HOST): mails stay in the outbox, for development only"
            );
            None
        }
    };
    let supervised = env(SUPERVISED).is_some();
    let conn = db::open(&db_path)?;
    let admin_email = env("SOTYWARE_SERVER_ADMIN_EMAIL")
        .map(|e| security::email(&e).ok_or("SOTYWARE_SERVER_ADMIN_EMAIL is not an email address"))
        .transpose()?;
    let config = Config {
        trust_proxy: env("SOTYWARE_SERVER_TRUST_PROXY").is_some_and(|v| v == "1"),
        admin_email,
        updates: store().filter(|_| supervised),
        ..Config::default()
    };
    let addr = address()?;
    let identity = identity()?;
    let state = AppState::new(conn, config);
    runtime()?.block_on(async move {
        tokio::spawn(sotyware_server::run_purge(std::sync::Arc::clone(&state)));
        if let Some(mailer) = mailer {
            tokio::spawn(mail::run(std::sync::Arc::clone(&state), mailer));
        }
        if let Some(dir) = env("SOTYWARE_SERVER_BACKUP_DIR") {
            tokio::spawn(sotyware_server::run_backups(db_path.clone(), dir.into()));
        }
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|e| format!("cannot listen on {addr}: {e}"))?;
        eprintln!(
            "sotyware-server: version {} listening on {addr} (database {})",
            version(),
            db_path.display()
        );
        if let Some(i) = &identity {
            eprintln!(
                "sotyware-server: this server's fingerprint, to enter in sotyware:\n\n    {}\n",
                i.fingerprint_text()
            );
        }
        let code = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(0));
        let (ends_with, updated) = (std::sync::Arc::clone(&code), std::sync::Arc::clone(&state));
        let stop = async move {
            tokio::select! {
                () = serving::asked_to_stop() => {}
                () = supervisor_gone(supervised) => {}
                () = updated.restart.notified() => {
                    ends_with.store(EXIT_UPDATED, std::sync::atomic::Ordering::SeqCst);
                }
            }
        };
        serving::run(state, listener, identity.as_ref(), stop).await?;
        Ok(code.load(std::sync::atomic::Ordering::SeqCst))
    })
}

/// Ends when `supervise` closes this process's standard input or is gone;
/// never when nothing supervises it.
async fn supervisor_gone(supervised: bool) {
    if !supervised {
        return std::future::pending().await;
    }
    let (gone, wait) = tokio::sync::oneshot::channel::<()>();
    // A thread of its own: a runtime waits for its blocking tasks, and this
    // read may never end.
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let _ = gone.send(());
    });
    let _ = wait.await;
}
