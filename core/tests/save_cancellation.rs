use std::{future::poll_fn, sync::mpsc, task::Poll};

use app::{DEFAULT_GREETING, Greeting, HostGreetings};
use serde_json::json;
use tokio::runtime::Builder;

async fn drop_save_while_its_write_is_queued(save: impl Future) -> mpsc::Sender<()> {
    let (release, gate) = mpsc::channel();
    // Keep the only blocking thread busy so the save can't finish before it is dropped.
    tokio::task::spawn_blocking(move || {
        let _ = gate.recv();
    });
    let mut save = std::pin::pin!(save);
    poll_fn(|cx| {
        assert!(save.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    release
}

#[test]
fn a_later_greeting_save_sees_the_cancelled_save() {
    let runtime = Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("greeting.json");
        let greeting = Greeting::load(&path).unwrap();
        let release = drop_save_while_its_write_is_queued(greeting.save("Hello!")).await;

        // A read must stay pending until the first save has updated the current value.
        let mut read = std::pin::pin!(greeting.get());
        poll_fn(|cx| {
            assert!(read.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        release.send(()).unwrap();
        assert_eq!(read.await, "Hello!");

        greeting.save(DEFAULT_GREETING).await.unwrap();
        assert!(path.exists(), "the second save must perform a replacement");
        assert_eq!(Greeting::load(&path).unwrap().get().await, DEFAULT_GREETING);
    });
}

#[test]
fn a_later_host_save_keeps_the_cancelled_save() {
    let runtime = Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("host-greetings.json");
        let hosts = HostGreetings::load(&path).unwrap();
        let first_host = "00000000-0000-4000-8000-000000000001";
        let second_host = "00000000-0000-4000-8000-000000000002";
        let first = json!({ "hostId": first_host, "greeting": "Hello!" });
        let second = json!({ "hostId": second_host, "greeting": "Hi!" });
        let release =
            drop_save_while_its_write_is_queued(hosts.run("save-host-greeting", &first)).await;

        let mut save = std::pin::pin!(hosts.run("save-host-greeting", &second));
        poll_fn(|cx| {
            assert!(save.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        release.send(()).unwrap();
        assert_eq!(save.await.unwrap(), second);
        let stored: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(
            stored,
            json!({ "hosts": { first_host: "Hello!", second_host: "Hi!" } })
        );
    });
}
