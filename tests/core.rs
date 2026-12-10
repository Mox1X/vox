use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use vox::{
    app::{App, LyricsStatus},
    ipc::{Feed, PlaybackMode, PlaybackState, TrackMetadata},
    lyrics::{LyricLine, LyricsError, LyricsProvider, SidecarLrc, parse_lrc},
    timeline::Timeline,
};

fn line(start_ms: u64, text: &str) -> LyricLine {
    LyricLine {
        start_ms,
        text: text.to_owned(),
    }
}

fn snapshot(
    generation: u64,
    id: u64,
    mode: PlaybackMode,
    time: Instant,
    position: Option<u64>,
) -> Feed {
    Feed::Snapshot {
        generation,
        received_at: time,
        playback: PlaybackState {
            mode,
            playback_id: Some(id),
            track: Some(TrackMetadata {
                path: PathBuf::from("/music/song.flac"),
                title: None,
                artist: None,
                album: None,
            }),
            position_ms: position,
            duration_ms: (mode != PlaybackMode::Loading).then_some(600),
        },
    }
}

#[test]
fn lrc_expands_tags_preserves_pauses_and_applies_global_offset() {
    let text = "\u{feff}[ar:Artist]\r\n[00:01.5][00:02.050]Repeat\r\n[00:00.01]Start\r\n[00:03]\r\n[00:60]Bad\r\n[00:02.]Bad\r\n[offset:+100]\r\n";
    assert_eq!(
        parse_lrc(text).unwrap(),
        vec![
            line(1400, "Repeat"),
            line(1950, "Repeat"),
            line(0, "Start"),
            line(2900, "")
        ],
    );
    assert_eq!(
        parse_lrc("[offset:-20]\n[01:00.001]Delayed").unwrap(),
        vec![line(60021, "Delayed")]
    );
    assert!(matches!(
        parse_lrc("[ar:Artist]\n[nope]Text"),
        Err(LyricsError::NoTimedLines)
    ));
}

#[tokio::test]
async fn sidecar_distinguishes_missing_usable_and_unreadable_lyrics() {
    let dir = tempfile::tempdir().unwrap();
    let track = TrackMetadata {
        path: dir.path().join("artist - song.live.flac"),
        title: None,
        artist: None,
        album: None,
    };
    let sidecar = dir.path().join("artist - song.live.lrc");
    assert!(SidecarLrc.load(&track).await.unwrap().is_none());
    std::fs::write(&sidecar, "[00:01]First").unwrap();
    assert_eq!(
        SidecarLrc.load(&track).await.unwrap(),
        Some(vec![line(1000, "First")])
    );
    std::fs::write(&sidecar, [0xff]).unwrap();
    let error = SidecarLrc.load(&track).await.unwrap_err();
    assert!(error.is::<std::io::Error>());
    std::fs::write(&sidecar, "[ar:Artist]").unwrap();
    let error = SidecarLrc.load(&track).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<LyricsError>(),
        Some(LyricsError::NoTimedLines)
    ));
}

#[test]
fn timeline_handles_exact_boundaries_ties_empty_and_backward_seek() {
    let timeline = Timeline::new(vec![
        line(500, ""),
        line(200, "A"),
        line(200, "B"),
        line(300, "C"),
    ]);
    assert_eq!(timeline.active_group(199), None);
    assert_eq!(timeline.next_group_start(None), Some(200));
    let first = timeline.active_group(200).unwrap();
    assert_eq!(timeline.active_group(299), Some(first));
    assert_eq!(
        &timeline.lines()[timeline.group_range(first).unwrap()],
        &[line(200, "A"), line(200, "B")]
    );
    assert_eq!(timeline.next_group_start(Some(first)), Some(300));
    assert_eq!(timeline.active_group(300), Some(first + 1));
    assert_eq!(timeline.active_group(u64::MAX), Some(first + 2));
    assert_eq!(timeline.active_group(200), Some(first));
    assert_eq!(Timeline::new(vec![]).active_group(0), None);
}

#[test]
fn app_projects_to_deadlines_clamps_and_reanchors_without_position_redraws() {
    let mut app = App::default();
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);
    let from = |mode, ms, position| snapshot(1, 1, mode, at(ms), position);
    assert!(
        app.apply_feed(from(PlaybackMode::Loading, 0, None))
            .request
            .is_none()
    );
    let key = app
        .apply_feed(from(PlaybackMode::Playing, 0, Some(100)))
        .request
        .unwrap()
        .key;
    assert!(app.finish_lyrics(
        key,
        Ok(Some(vec![
            line(120, "First"),
            line(200, "Second"),
            line(351, "Beyond projection"),
            line(600, "End"),
            line(601, "Beyond duration"),
        ]))
    ));
    assert!(!app.refresh_active(at(19)));
    assert_eq!(app.next_redraw(), Some(at(20)));
    assert!(app.refresh_active(at(20)));
    assert_eq!(app.active_group(), Some(0));

    let update = app.apply_feed(from(PlaybackMode::Playing, 21, Some(121)));
    assert!(!update.redraw && update.request.is_none());
    assert_eq!(app.next_redraw(), Some(at(100)));
    // A fresh anchor can move the projected position backwards.
    app.apply_feed(from(PlaybackMode::Playing, 22, Some(100)));
    assert!(app.refresh_active(at(1000)));
    assert_eq!(app.active_group(), Some(1));
    assert_eq!(app.next_redraw(), None);

    app.apply_feed(from(PlaybackMode::Playing, 1100, Some(560)));
    assert!(app.refresh_active(at(1100)));
    assert_eq!(app.next_redraw(), Some(at(1140)));
    assert!(app.refresh_active(at(2500)));
    assert_eq!(app.active_group(), Some(3));
    assert_eq!(app.next_redraw(), None);

    app.apply_feed(from(PlaybackMode::Paused, 2500, Some(150)));
    assert!(app.refresh_active(at(5000)));
    assert_eq!(app.active_group(), Some(0));
    assert_eq!(app.next_redraw(), None);
    app.apply_feed(from(PlaybackMode::Playing, 5100, None));
    assert!(app.refresh_active(at(5200)));
    assert_eq!(app.active_group(), None);
    assert_eq!(app.next_redraw(), None);
}

#[test]
fn app_invalidates_lyrics_for_repeat_disconnect_and_reused_id() {
    let mut app = App::default();
    let now = Instant::now();
    let playing = |generation, id| snapshot(generation, id, PlaybackMode::Playing, now, Some(10));
    let first = app.apply_feed(playing(1, 1)).request.unwrap().key;
    // The player can skip the loading snapshot when the current track changes.
    let repeated = app.apply_feed(playing(1, 2)).request.unwrap().key;
    assert!(!app.finish_lyrics(first, Ok(Some(vec![line(0, "Old lyrics")]))));
    assert!(app.finish_lyrics(repeated, Ok(Some(vec![line(0, "Current lyrics")]))));
    app.refresh_active(now);
    assert_eq!(app.active_group(), Some(0));

    assert!(app.apply_feed(Feed::Disconnected).redraw);
    assert!(matches!(app.lyrics(), LyricsStatus::Waiting));
    assert_eq!(app.active_group(), None);
    let restarted = app.apply_feed(playing(2, 1)).request.unwrap().key;
    assert_ne!(restarted, first);
    assert!(!app.finish_lyrics(first, Ok(None)));
    assert!(app.finish_lyrics(restarted, Ok(None)));
    assert!(matches!(app.lyrics(), LyricsStatus::Missing));
}
