//! The RSSTube server program.
//!
//!   rsstube-server [--data <folder>] [--media <folder>] [--listen <address:port>] [--trust-proxy] [--with-parent]
//!   rsstube-server --check [--listen <address:port>]
//!
//! `--media` is where a home server keeps videos as files, on another disk if need be.
//! Without it, it keeps none.
//!
//! `--with-parent` is for the desktop app, which starts its own server: it stops when
//! the app that started it is gone (its input closes), however the app ended.
//!
//! `--check` starts nothing: it asks the server already running here whether it
//! answers, and says so by how it ends. It is a container's health check.
//!
//! Or the same from the environment, as a container sets it: RSSTUBE_DATA,
//! RSSTUBE_MEDIA, RSSTUBE_LISTEN, RSSTUBE_TRUST_PROXY=1.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rsstube_server::database::Database;
use rsstube_server::fetch::Network;
use rsstube_server::server::http::{self, Options};
use rsstube_server::server::App;
use rsstube_server::updates::GitHub;
use rsstube_server::youtube::Web;

fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as i64).unwrap_or(0) }

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str, variable: &str| -> Option<String> {
        arguments.iter().position(|argument| argument == name).and_then(|at| arguments.get(at + 1).cloned()).or_else(|| std::env::var(variable).ok().filter(|value| !value.is_empty()))
    };
    if arguments.iter().any(|argument| argument == "--help" || argument == "-h") {
        println!("rsstube-server [--data <folder>] [--media <folder>] [--listen <address:port>] [--trust-proxy] [--with-parent]\nrsstube-server --check [--listen <address:port>]");
        return;
    }
    let data = PathBuf::from(value("--data", "RSSTUBE_DATA").unwrap_or_else(|| "data".into()));
    let media = value("--media", "RSSTUBE_MEDIA").map(PathBuf::from);
    let listen = value("--listen", "RSSTUBE_LISTEN").unwrap_or_else(|| "0.0.0.0:8787".into());
    if arguments.iter().any(|argument| argument == "--check") { std::process::exit(if http::is_answering(&listen) { 0 } else { 1 }); }
    let options = Options { trust_proxy: arguments.iter().any(|argument| argument == "--trust-proxy") || std::env::var("RSSTUBE_TRUST_PROXY").is_ok_and(|value| value == "1") };

    if let Err(error) = std::fs::create_dir_all(&data) { eprintln!("Can't use the folder {}: {error}", data.display()); std::process::exit(1); }
    let database = match Database::open(Some(&data.join("rsstube.db")), Arc::new(now)) {
        Ok(database) => Arc::new(database),
        Err(error) => { eprintln!("Can't open the library file: {}", error.0); std::process::exit(1); }
    };
    let app = App::new(database, Arc::new(Web { fetch: Network::new(), now }), Arc::new(GitHub::new()), Arc::new(now), media);
    let server = match tiny_http::Server::http(&listen) {
        Ok(server) => Arc::new(server),
        Err(error) => { eprintln!("Can't listen on {listen}: {error}"); std::process::exit(1); }
    };
    // The address it really got: asked for port 0, it was given a free one. The app
    // that started it reads this line to know where it is.
    let listening = server.server_addr().to_string();
    println!("RSSTube server {} on http://{listening}, keeping its library in {}", env!("CARGO_PKG_VERSION"), data.display());
    if app.database.needs_setup().unwrap_or(false) { println!("No user yet: open it in a browser to make the first one, who is the admin."); }

    let saving = app.keep_saving();
    let tending = app.keep_media();
    // Asked to stop (Ctrl-C, or a container being stopped): stop taking requests,
    // then write what hasn't been written.
    let stopping = server.clone();
    ctrlc::set_handler(move || stopping.unblock()).expect("the stop signal");
    if arguments.iter().any(|argument| argument == "--with-parent") {
        let orphaned = server.clone();
        std::thread::spawn(move || {
            // Nothing is ever sent: reading ends when the other end is gone.
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            orphaned.unblock();
        });
    }
    http::serve(app.clone(), server, options);
    app.stop();
    // A file being taken in is finished or left where it was: nothing to wait for.
    tending.thread().unpark();
    let _ = saving.join();
    println!("Stopped; everything is saved.");
}
