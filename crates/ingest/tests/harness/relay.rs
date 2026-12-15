//! `ingest` needs fixed ports before it starts the child. Keep each TCP
//! listener bound for the whole run, including the gap between children.
//! A child registers its own bound ports over the `-config` Unix socket.

use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use tokio::io::{AsyncReadExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream, UnixListener};
use tokio::sync::oneshot;
use tokio::task::JoinSet;

static RUNS: AtomicU64 = AtomicU64::new(0);

pub(super) struct Relay {
    pub upstream: u16,
    pub zmq: u16,
    pub metrics: u16,
    pub control: u16,
    pub path: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<io::Result<()>>>,
}

impl Relay {
    pub fn start() -> Self {
        let path = std::env::temp_dir().join(format!(
            "ingest-{}-{}.sock",
            std::process::id(),
            RUNS.fetch_add(1, Ordering::Relaxed)
        ));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
            .unwrap();
        let guard = runtime.enter();
        let listeners = std::array::from_fn(|_| {
            let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            TcpListener::from_std(listener).unwrap()
        });
        let [upstream, zmq, metrics, control] = listeners
            .each_ref()
            .map(|listener| listener.local_addr().unwrap().port());
        let children = UnixListener::bind(&path).unwrap();
        drop(guard);
        let (stop, stopped) = oneshot::channel();
        // The tests block while waiting for the real process.
        let thread = thread::spawn(move || {
            runtime.block_on(async {
                tokio::select! {
                    _ = stopped => Ok(()),
                    result = serve(children, listeners) => result,
                }
            })
        });
        Self {
            upstream,
            zmq,
            metrics,
            control,
            path,
            stop: Some(stop),
            thread: Some(thread),
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        drop(self.stop.take());
        let result = self.thread.take().unwrap().join();
        std::fs::remove_file(&self.path).ok();
        if !thread::panicking() {
            result.unwrap().unwrap();
        }
    }
}

#[test]
fn all_four_ports_are_already_bound_before_the_child_starts() {
    let relay = Relay::start();
    for port in [relay.upstream, relay.zmq, relay.metrics, relay.control] {
        let error = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
    }
}

async fn serve(children: UnixListener, listeners: [TcpListener; 4]) -> io::Result<()> {
    loop {
        let (mut child, _) = children.accept().await?;
        let [upstream, zmq, metrics, control] = &listeners;
        let upstream_port = child.read_u16().await?;
        let zmq_port = child.read_u16().await?;
        let metrics_port = child.read_u16().await?;
        let control_port = child.read_u16().await?;
        // EOF ends this generation and drops its connections. Clients can
        // already queue on the same listeners for the next child.
        tokio::select! {
            biased;
            _ = child.read_u8() => (),
            result = forward(upstream, upstream_port) => result?,
            result = forward(zmq, zmq_port) => result?,
            result = forward(metrics, metrics_port) => result?,
            result = forward(control, control_port) => result?,
        }
    }
}

async fn forward(listener: &TcpListener, port: u16) -> io::Result<()> {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (mut client, _) = accepted?;
                let mut server = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
                connections.spawn(async move {
                    // Tests deliberately cut connections from either end.
                    copy_bidirectional(&mut client, &mut server).await.ok();
                });
            }
            Some(result) = connections.join_next() => result.unwrap(),
        }
    }
}
