//! HTTP/2 against another implementation (`h2`), to be sure that both understand the same.
mod common;
use bytes::Bytes;
use common::Authority;
use lb_net::{Cancel, Config, Error, Fetcher, Request};
use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

fn serve(tls: Arc<rustls::ServerConfig>, connections: Arc<AtomicUsize>) -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let acceptor = tokio_rustls::TlsAcceptor::from(tls);
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                connections.fetch_add(1, Ordering::Relaxed);
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let Ok(s) = acceptor.accept(socket).await else {
                        return;
                    };
                    let mut c = h2::server::handshake(s).await.unwrap();
                    let mut served = 0;
                    while let Some(Ok((request, reply))) = c.accept().await {
                        served += 1;
                        if request.uri().path() == "/adios" && served > 1 {
                            c.abrupt_shutdown(h2::Reason::NO_ERROR);
                            continue;
                        }
                        tokio::spawn(answer(request, reply));
                    }
                });
            }
        });
    });
    address
}

async fn answer(
    request: http::Request<h2::RecvStream>,
    mut reply: h2::server::SendResponse<Bytes>,
) {
    let path = request.uri().path().to_string();
    let head = |status: u16| {
        http::Response::builder()
            .status(status)
            .header("x-ruta", &path)
            .header(
                "x-largo",
                "a".repeat(if path == "/cabeceras" { 40_000 } else { 1 }),
            )
            .body(())
            .unwrap()
    };
    match path.as_str() {
        "/grande" => {
            let mut s = reply.send_response(head(200), false).unwrap();
            for i in 0..600u32 {
                let block = Bytes::from(vec![i as u8; 16_384]);
                s.reserve_capacity(block.len());
                while s.capacity() < block.len() {
                    if std::future::poll_fn(|cx| s.poll_capacity(cx))
                        .await
                        .is_none()
                    {
                        return;
                    }
                }
                if s.send_data(block, i == 599).is_err() {
                    return;
                }
            }
        }
        "/subida" => {
            let mut body = request.into_body();
            let mut n = 0;
            while let Some(Ok(b)) = body.data().await {
                n += b.len();
                let _ = body.flow_control().release_capacity(b.len());
            }
            let mut s = reply.send_response(head(200), false).unwrap();
            s.send_data(Bytes::from(n.to_string()), true).unwrap();
        }
        "/corta" => {
            let mut s = reply.send_response(head(200), false).unwrap();
            s.send_data(Bytes::from_static(b"mitad"), false).unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            s.send_reset(h2::Reason::INTERNAL_ERROR);
        }
        "/lento" => tokio::time::sleep(Duration::from_secs(30)).await,
        "/vacio" => {
            reply.send_response(head(204), true).unwrap();
        }
        _ => {
            let mut s = reply.send_response(head(200), false).unwrap();
            s.send_data(Bytes::from(path), true).unwrap();
        }
    }
}

#[test]
fn everything_over_one_connection() {
    let ca = Authority::new();
    let count = Arc::new(AtomicUsize::new(0));
    let address = serve(ca.server_h2("dos.example"), count.clone());
    let f = Fetcher::new(Config {
        roots: Some(ca.roots.clone()),
        names: [("dos.example".to_string(), address)].into(),
        ..Config::default()
    })
    .unwrap();
    let get = |p: &str| {
        let url = format!("https://dos.example{p}").parse().unwrap();
        f.fetch(Request::navigate(url), &Cancel::default())
    };
    assert_eq!(*get("/a").unwrap().body, b"/a");
    assert_eq!(get("/vacio").unwrap().status, 204);
    let r = get("/cabeceras").unwrap();
    assert_eq!(r.headers.get("x-largo").unwrap().len(), 40_000);
    thread::scope(|t| {
        for i in 0..150 {
            let get = &get;
            t.spawn(move || {
                assert_eq!(
                    *get(&format!("/{i}")).unwrap().body,
                    format!("/{i}").into_bytes()
                )
            });
        }
        for _ in 0..3 {
            t.spawn(|| {
                let b = get("/grande").unwrap().body;
                assert_eq!(b.len(), 600 * 16_384);
                assert!(b.iter().enumerate().all(|(i, x)| *x == (i / 16_384) as u8));
            });
        }
    });
    let up = Request {
        method: "POST".into(),
        body: vec![7; 3_000_000],
        ..Request::navigate("https://dos.example/subida".parse().unwrap())
    };
    assert_eq!(*f.fetch(up, &Cancel::default()).unwrap().body, b"3000000");
    assert_eq!(get("/corta").unwrap_err(), Error::Protocol);
    let cancel = Cancel::default();
    let stop = cancel.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        stop.cancel();
    });
    let slow = Request::navigate("https://dos.example/lento".parse().unwrap());
    assert_eq!(f.fetch(slow, &cancel).unwrap_err(), Error::Cancelled);
    assert_eq!(*get("/b").unwrap().body, b"/b");
    assert_eq!(count.load(Ordering::Relaxed), 1);
    // The server says goodbye: what was asked for is asked again over another connection.
    assert_eq!(*get("/adios").unwrap().body, b"/adios");
    assert_eq!(count.load(Ordering::Relaxed), 2);
}
