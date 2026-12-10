use std::{path::PathBuf, time::Duration};

use tokio::{io::AsyncWriteExt, net::UnixListener, sync::watch, time::timeout};
use vox::ipc::{self, Feed, PlaybackMode};

const PLAYING: &[u8] = br#"{"version":1,"type":"now_playing","state":"playing","playback_id":1,"track":{"path":"/music/song.flac","title":"Song","artist":null,"album":null},"position_ms":100,"duration_ms":1000}"#;
const STOPPED: &[u8] = br#"{"version":1,"type":"now_playing","state":"stopped","playback_id":null,"track":null,"position_ms":null,"duration_ms":null}"#;

async fn until(receiver: &mut watch::Receiver<Feed>, condition: impl Fn(&Feed) -> bool) -> Feed {
    timeout(Duration::from_secs(3), receiver.wait_for(condition))
        .await
        .expect("timed out waiting for socket update")
        .unwrap()
        .clone()
}

#[tokio::test]
async fn socket_frames_partial_input_and_recovers_after_protocol_error_and_eof() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("now-playing.sock");
    let server = UnixListener::bind(&path).unwrap();
    let (sender, mut receiver) = watch::channel(Feed::Disconnected);
    let worker = tokio::spawn(async move { ipc::subscribe(&path, sender).await });

    let (mut stream, _) = server.accept().await.unwrap();
    until(&mut receiver, |feed| matches!(feed, Feed::AwaitingSnapshot)).await;
    stream.write_all(&PLAYING[..30]).await.unwrap();
    tokio::task::yield_now().await;
    assert!(matches!(*receiver.borrow(), Feed::AwaitingSnapshot));
    stream.write_all(&PLAYING[30..]).await.unwrap();
    stream.write_all(b"\n").await.unwrap();

    let first = until(&mut receiver, |feed| matches!(feed, Feed::Snapshot { .. })).await;
    let Feed::Snapshot {
        generation,
        playback,
        ..
    } = first
    else {
        panic!("expected snapshot")
    };
    assert_eq!(playback.mode, PlaybackMode::Playing);
    assert_eq!(playback.playback_id, Some(1));
    assert_eq!(playback.position_ms, Some(100));
    assert_eq!(
        playback.track.unwrap().path,
        PathBuf::from("/music/song.flac")
    );

    stream.write_all(b"{bad JSON}\n").await.unwrap();
    until(&mut receiver, |feed| matches!(feed, Feed::Disconnected)).await;
    let (mut next, _) = timeout(Duration::from_secs(3), server.accept())
        .await
        .unwrap()
        .unwrap();
    next.write_all(PLAYING).await.unwrap();
    next.write_all(b"\n").await.unwrap();
    let second = until(&mut receiver, |feed| matches!(feed, Feed::Snapshot { .. })).await;
    assert!(
        matches!(second, Feed::Snapshot { generation: next, playback, .. }
        if next != generation && playback.playback_id == Some(1))
    );
    next.write_all(STOPPED).await.unwrap();
    next.write_all(b"\n").await.unwrap();
    until(&mut receiver, |feed| {
        matches!(feed, Feed::Snapshot { playback, .. }
        if playback.mode == PlaybackMode::Stopped)
    })
    .await;
    drop(next);
    until(&mut receiver, |feed| matches!(feed, Feed::Disconnected)).await;
    drop(receiver);
    timeout(Duration::from_secs(1), worker)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn socket_rejects_oversized_unterminated_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("now-playing.sock");
    let server = UnixListener::bind(&path).unwrap();
    let (sender, mut receiver) = watch::channel(Feed::Disconnected);
    tokio::spawn(async move { ipc::subscribe(&path, sender).await });

    let (mut stream, _) = server.accept().await.unwrap();
    until(&mut receiver, |feed| matches!(feed, Feed::AwaitingSnapshot)).await;
    stream.write_all(&vec![b' '; 65_537]).await.unwrap();
    until(&mut receiver, |feed| matches!(feed, Feed::Disconnected)).await;
}
