//! Annulation à chaque phase : la socket se ferme et le fichier incomplet disparaît.

use super::*;
use crate::request::{FileRef, ProxyKind};
use proxies::proxy;
use servers::{acceptor, next, read_head, serve};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio_rustls::TlsAcceptor;

/// Comment le serveur se comporte avant d'attendre la coupure.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Server {
    /// Ne répond jamais.
    Silent,
    /// Répond par un corps sans fin.
    Endless,
}

/// Prévient quand une connexion se termine, quelle qu'en soit la façon.
async fn watched(kind: Server, tls: Option<TlsAcceptor>) -> (u16, UnboundedReceiver<()>) {
    let (sender, closed) = mpsc::unbounded_channel();
    let port = serve(move |stream| {
        let (sender, tls) = (sender.clone(), tls.clone());
        async move {
            match tls {
                None => hold(stream, kind).await,
                // Une négociation qui échoue est déjà la coupure attendue.
                Some(tls) => {
                    if let Ok(stream) = tls.accept(stream).await {
                        hold(stream, kind).await;
                    }
                }
            }
            let _ = sender.send(());
        }
    });
    (port.await, closed)
}

async fn hold(mut stream: impl AsyncRead + AsyncWrite + Unpin, kind: Server) {
    if kind == Server::Endless {
        read_head(&mut stream).await;
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
        while stream.write_all(&[b'z'; 16384]).await.is_ok() {}
    } else {
        let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
    }
}

/// Abandonne l'envoi dès que `phase` est annoncée, puis vérifie qu'il ne reste rien.
async fn cancel(bench: Bench, request: Resolved, phase: Phase) {
    let bench = Arc::new(bench);
    let (sender, mut reached) = mpsc::unbounded_channel();
    let sending = tokio::spawn({
        let bench = bench.clone();
        async move {
            let note = move |event| {
                let _ = sender.send(event);
            };
            bench.client.send(&request, None, &note).await.is_ok()
        }
    });
    while next(&mut reached).await != Event::Phase(phase) {}
    if phase == Phase::Download {
        // Le fichier existe pendant la réception : sa disparition prouve quelque chose.
        while bench.stored() == 0 {
            tokio::task::yield_now().await;
        }
    }
    sending.abort();
    assert!(sending.await.unwrap_err().is_cancelled(), "{phase:?}");
    assert_eq!(bench.stored(), 0, "fichier incomplet oublié");
}

async fn assert_closed(mut closed: UnboundedReceiver<()>) {
    next(&mut closed).await;
}

#[tokio::test]
async fn during_the_name_lookup() {
    cancel(Bench::new(), get("http://muet.test/"), Phase::Dns).await;
}

#[tokio::test]
async fn during_the_proxy_negotiation() {
    for kind in [ProxyKind::Http, ProxyKind::Socks4, ProxyKind::Socks5] {
        let (port, closed) = watched(Server::Silent, None).await;
        let request = Resolved {
            proxy: proxy(kind, port, None),
            ..get("https://a.test/")
        };
        cancel(Bench::new(), request, Phase::Proxy).await;
        assert_closed(closed).await;
    }
}

#[tokio::test]
async fn during_the_tls_negotiation() {
    let (port, closed) = watched(Server::Silent, None).await;
    let request = get(format!("https://a.test:{port}/"));
    cancel(Bench::new(), request, Phase::Tls).await;
    assert_closed(closed).await;
}

#[tokio::test]
async fn during_the_upload() {
    let (port, closed) = watched(Server::Silent, None).await;
    let (_folder, body) = endless_file();
    let request = Resolved {
        body,
        ..get(format!("http://a.test:{port}/"))
    };
    cancel(Bench::new(), request, Phase::Send).await;
    assert_closed(closed).await;
}

/// Assez gros pour que l'envoi ne soit jamais fini au moment de l'annulation. Vide sur le disque
/// sous Linux, mais Windows réserve la place : la taille reste modérée.
pub fn endless_file() -> (TempDir, Body) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("creux");
    let size = 4 * 1024 * 1024 * 1024;
    std::fs::File::create(&path).unwrap().set_len(size).unwrap();
    (folder, Body::File(FileRef { path, size }))
}

#[tokio::test]
async fn while_waiting_and_while_receiving() {
    for alpn in [None, Some("http/1.1"), Some("h2")] {
        for (kind, phase) in [
            (Server::Silent, Phase::Wait),
            (Server::Endless, Phase::Download),
        ] {
            // Le serveur sans fin est écrit en HTTP/1.1.
            if alpn == Some("h2") && kind == Server::Endless {
                continue;
            }
            let bench = Bench::new();
            let identity = bench.authority.identity(&["a.test"]);
            let tls = alpn.map(|alpn| acceptor(identity, &[alpn], None));
            let scheme = if alpn.is_some() { "https" } else { "http" };
            let (port, closed) = watched(kind, tls).await;
            let request = get(format!("{scheme}://a.test:{port}/"));
            cancel(bench, request, phase).await;
            assert_closed(closed).await;
        }
    }
}
