use super::*;
use crate::i18n::{self, Lang};
use tw_core::session_state::Tone;

fn frame(received: bool, payload: &[u8], fcs_ok: bool) -> HdlcFrameEvent {
    HdlcFrameEvent { received, payload: payload.to_vec(), fcs_ok, time_ms: 1_700_000_000_123 }
}

fn plain(lines: &[Vec<Span>]) -> Vec<String> {
    lines.iter().map(|l| l.iter().map(|s| s.text.as_str()).collect::<String>()).collect()
}

fn status(protocol: Protocol, sending: bool) -> TransferStatus {
    TransferStatus { elapsed_ms: 65_000, ..placeholder(protocol, sending) }
}

#[test]
fn hex_input_accepts_the_forms_of_0_3_2_and_says_why_it_refuses_others() {
    assert_eq!(parse_hex("01 02 0a"), Ok(vec![1, 2, 10]));
    assert_eq!(parse_hex("0x01,0x02"), Ok(vec![1, 2]));
    assert_eq!(parse_hex("01020A"), Ok(vec![1, 2, 10]));
    assert_eq!(parse_hex("DE-AD:be_ef;00"), Ok(vec![0xde, 0xad, 0xbe, 0xef, 0]));
    assert_eq!(parse_hex("1 2 FF"), Ok(vec![1, 2, 255]), "one digit is one byte when there are several groups");
    assert_eq!(parse_hex("  "), Err(HexError::Empty));
    assert_eq!(parse_hex("12 zz"), Err(HexError::NotHex("zz".into())));
    assert_eq!(parse_hex("123"), Err(HexError::OddAlone));
    assert_eq!(parse_hex("01 123"), Err(HexError::Odd("123".into())));
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        for e in [HexError::Empty, HexError::NotHex("zz".into()), HexError::OddAlone, HexError::Odd("123".into())] {
            assert!(!e.text().is_empty() && !e.text().starts_with("hdlc."), "{lang:?} {e:?}");
        }
    }
}

#[test]
fn text_frames_turn_typed_escapes_into_control_characters() {
    assert_eq!(text_payload("AT\\r\\n"), b"AT\r\n");
    assert_eq!(text_payload("h\u{ec}"), "h\u{ec}".as_bytes());
    assert_eq!(text_payload("a\\x"), b"a\\x");
}

#[test]
fn bytes_are_shown_as_hex_and_text_and_cut_with_an_ellipsis() {
    assert_eq!(hex(&[1, 0xab, 255], 64), "01 AB FF");
    assert_eq!(hex(&[1, 2, 3], 2), "01 02 …");
    assert_eq!(ascii(b"Hi\x00\x7f!", 64), "Hi··!");
    assert_eq!(ascii(b"abcdef", 3), "abc");
    assert!(clock(1_700_000_000_123).ends_with(".123"), "{}", clock(1_700_000_000_123));
    assert_eq!(clock(0).len(), "00:00:00.000".len());
}

#[test]
fn progress_numbers_follow_0_3_2() {
    // 100,000 of 400,000 bytes after 4 s: 25,000 B/s, 12 s left.
    let st = TransferStatus {
        file: Some("a.bin".into()),
        size: Some(400_000),
        bytes: 100_000,
        total_bytes: 100_000,
        elapsed_ms: 4000,
        ..placeholder(Protocol::Ymodem, true)
    };
    let p = Progress::of(&st, 3000);
    assert_eq!((p.rate, p.left_ms, p.elapsed_ms), (Some(25_000), Some(12_000), 4000));
    assert_eq!(p.fraction(), Some(0.25));
    assert!(!p.waiting());
    // No rate before half a second; the clock shows the wall time when it is ahead (a silent remote side).
    let early = Progress::of(&TransferStatus { elapsed_ms: 400, ..st.clone() }, 9000);
    assert_eq!((early.rate, early.left_ms, early.elapsed_ms), (None, None, 9000));
    // An unknown size: no share, no time left.
    let open = Progress::of(&TransferStatus { size: None, ..st.clone() }, 0);
    assert_eq!((open.fraction(), open.left_ms), (None, None));
    // A file of no bytes is whole.
    assert_eq!(Progress::of(&TransferStatus { size: Some(0), bytes: 0, ..st }, 0).fraction(), Some(1.0));
    assert!(Progress::of(&placeholder(Protocol::Zmodem, false), 0).waiting());
}

#[test]
fn progress_texts_are_localized_and_use_the_core_units() {
    let st = TransferStatus {
        file: Some("a.bin".into()),
        size: Some(2048),
        bytes: 1024,
        total_bytes: 1024,
        elapsed_ms: 2000,
        ..placeholder(Protocol::Xmodem, false)
    };
    let p = Progress::of(&st, 0);
    let _l = i18n::test_lang(Lang::En);
    assert_eq!(p.bytes_text(), "1.0 KB of 2.0 KB");
    assert_eq!(p.rate_text().as_deref(), Some("512 B/s"));
    assert_eq!(p.time_text(), "2 s left");
    drop(_l);
    let _l = i18n::test_lang(Lang::Ko);
    assert_eq!(p.bytes_text(), "1.0 KB / 2.0 KB");
    assert_eq!(p.time_text(), i18n::tf("transfer.left", &[("time", &i18n::duration(2000))]));
    let unknown = Progress::of(&TransferStatus { size: None, ..st }, 0);
    assert_eq!(
        (unknown.bytes_text().as_str(), unknown.time_text().as_str()),
        ("1.0 KB", i18n::duration(2000).as_str())
    );
}

#[test]
fn the_end_of_a_transfer_writes_a_summary_line_in_the_language_of_the_app() {
    let files = [
        DoneFile { name: "a.bin".into(), path: Some("C:\\dl\\a.bin".into()), bytes: 1024 },
        DoneFile { name: "b.bin".into(), path: Some("C:\\dl\\b (1).bin".into()), bytes: 2048 },
    ];
    let mut done = status(Protocol::Zmodem, false);
    done.outcome = Some(Outcome::Done);
    let _l = i18n::test_lang(Lang::En);
    let one = plain(&end_lines(&done, &files[..1]));
    assert_eq!(one, ["✔ Received a.bin (1.0 KB) in 1 min 5 s · ZMODEM", "  → C:\\dl\\a.bin"]);
    let two = plain(&end_lines(&done, &files));
    assert_eq!(two[0], "✔ Received 2 files (3.0 KB) in 1 min 5 s · ZMODEM");
    assert_eq!(two.len(), 3, "a receive lists where the files went");
    let mut sent = status(Protocol::Ymodem, true);
    sent.outcome = Some(Outcome::Done);
    assert_eq!(
        plain(&end_lines(&sent, &files[..1])),
        ["✔ Sent a.bin (1.0 KB) in 1 min 5 s · YMODEM"],
        "a send lists no paths"
    );
    let tones: Vec<Tone> = end_lines(&sent, &files[..1])[0].iter().map(|s| s.tone).collect();
    assert_eq!(tones, [Tone::Ok, Tone::Plain]);
    drop(_l);

    let mut cancelled = status(Protocol::Xmodem, true);
    cancelled.outcome = Some(Outcome::Cancelled);
    cancelled.total_bytes = 5000;
    let mut failed = status(Protocol::Xmodem1k, true);
    failed.outcome = Some(Outcome::Failed);
    failed.message = Some(tw_core::Msg::new("msg.xfer_timeout"));
    let _l = i18n::test_lang(Lang::En);
    assert_eq!(plain(&end_lines(&cancelled, &[])), ["Transfer cancelled after 4.9 KB."]);
    assert_eq!(plain(&end_lines(&failed, &[])), ["✖ XMODEM-1K transfer failed: timed out waiting for the remote side"]);
    drop(_l);
    let _l = i18n::test_lang(Lang::Ko);
    let received = i18n::msg(
        &tw_core::Msg::new("msg.transfer_received")
            .with("what", tw_core::Msg::text("a.bin"))
            .with("size", "1.0 KB")
            .with("time", i18n::duration(65_000))
            .with("protocol", "ZMODEM"),
    );
    assert_eq!(plain(&end_lines(&done, &files[..1]))[0], format!("\u{2714} {received}"));
    let sent_text = i18n::msg(
        &tw_core::Msg::new("msg.transfer_sent")
            .with("what", tw_core::Msg::text("a.bin"))
            .with("size", "1.0 KB")
            .with("time", i18n::duration(65_000))
            .with("protocol", "YMODEM"),
    );
    assert!(plain(&end_lines(&sent, &files[..1]))[0].ends_with(&sent_text));
    assert!(plain(&end_lines(&failed, &[]))[0].contains("XMODEM-1K"));
    assert!(end_lines(&placeholder(Protocol::Zmodem, true), &[]).is_empty(), "no outcome: nothing to say");
}

#[test]
fn hdlc_send_and_record_lines() {
    let mut st = HdlcSendStatus {
        file: "fw.bin".into(),
        size: 2048,
        bytes: 2048,
        frames: 8,
        elapsed_ms: 2000,
        outcome: None,
        message: None,
    };
    assert!(hdlc_send_end_line(&st).is_none(), "progress says nothing");
    let _l = i18n::test_lang(Lang::En);
    st.outcome = Some(Outcome::Done);
    let line = |st: &HdlcSendStatus| hdlc_send_end_line(st).unwrap().iter().map(|s| s.text.clone()).collect::<String>();
    assert_eq!(line(&st), "✔ Sent fw.bin as 8 HDLC frames (2.0 KB) in 2 s");
    st.outcome = Some(Outcome::Cancelled);
    assert_eq!(line(&st), "HDLC send cancelled after 8 frames (2.0 KB).");
    st.outcome = Some(Outcome::Failed);
    st.message = Some(tw_core::Msg::text("boom"));
    assert_eq!(line(&st), "✖ HDLC send failed: boom");
    let rec: String = hdlc_record_end_line("C:\\p.bin", 10, 2).iter().map(|s| s.text.clone()).collect();
    assert_eq!(rec, "Recorded 2 HDLC frame payloads (10 B) → C:\\p.bin");
}

#[test]
fn the_frame_buffer_keeps_2000_draws_500_and_refreshes_every_tenth_of_a_second() {
    let mut s = HdlcState::default();
    let t0 = Instant::now();
    assert_eq!(s.refresh(t0), None, "nothing to show");
    for i in 0..2500u32 {
        s.push_frame(&frame(i % 2 == 0, &i.to_be_bytes(), i % 10 != 0));
    }
    // Frames are kept up to 2,000 (the oldest go) but none has appeared before the first refresh.
    assert_eq!(s.total(), 0);
    assert_eq!(s.refresh(t0), None, "the first refresh is at once");
    assert_eq!(s.total(), 2000);
    assert_eq!(s.drawn().len(), DRAWN_FRAMES);
    assert_eq!(s.not_drawn(), 1500);
    assert_eq!(s.bad(), 200, "every tenth FCS is wrong; 2000 kept");
    // The newest are the drawn ones, oldest first.
    let seqs: Vec<u64> = s.drawn().map(|r| r.seq).collect();
    assert_eq!(*seqs.last().unwrap(), 2500);
    assert_eq!(seqs.windows(2).filter(|w| w[1] == w[0] + 1).count(), DRAWN_FRAMES - 1);
    assert_eq!(s.drawn().next().unwrap().payload, 2000u32.to_be_bytes());
    // New frames wait for the next refresh time.
    s.push_frame(&frame(true, &[1], true));
    let wait = s.refresh(t0 + Duration::from_millis(30)).expect("not yet");
    assert!(wait <= Duration::from_millis(70) && wait > Duration::from_millis(60), "{wait:?}");
    assert_eq!(s.total(), 1999, "the new frame pushed the oldest out before it appears");
    assert_eq!(s.refresh(t0 + REFRESH), None);
    assert_eq!(s.total(), 2000, "the buffer is full: one in, one out");
    assert_eq!(s.drawn().last().unwrap().seq, 2501);
    // Clear empties the table and the buffer.
    s.clear();
    assert_eq!((s.total(), s.drawn().len(), s.bad()), (0, 0, 0));
    s.push_frame(&frame(true, &[9], true));
    assert_eq!(s.refresh(t0 + Duration::from_secs(1)), None);
    assert_eq!(s.total(), 1);
}

#[test]
fn a_long_payload_is_cut_for_memory_and_keeps_its_real_length() {
    let mut s = HdlcState::default();
    s.push_frame(&frame(true, &vec![7u8; 10_000], true));
    s.refresh(Instant::now());
    let r = s.drawn().next().unwrap();
    assert_eq!((r.len, r.payload.len()), (10_000, KEEP_BYTES));
}

#[test]
fn counts_read_one_and_many() {
    let _l = i18n::test_lang(Lang::En);
    assert_eq!(
        (frames_text(1).as_str(), frames_text(0).as_str(), frames_text(7).as_str()),
        ("1 frame", "0 frames", "7 frames")
    );
    assert_eq!((errors_text(1).as_str(), errors_text(3).as_str()), ("1 FCS error", "3 FCS errors"));
    drop(_l);
    let _l = i18n::test_lang(Lang::Ko);
    assert_eq!(frames_text(1), i18n::t("hdlc.frames_one"));
    assert_eq!(frames_text(7), i18n::tf("hdlc.frames_other", &[("n", "7")]));
    assert!(frames_text(7).contains('7') && frames_text(7) != "7 frames");
}

#[test]
fn the_panel_goes_beside_the_terminal_while_it_keeps_60_columns_else_below() {
    let cell = 8.4;
    let least = side_terminal_min(cell) + SIDE_PANEL_MIN;
    assert_eq!(placement(1400.0, cell), Placement::Side);
    assert_eq!(placement(least, cell), Placement::Side);
    assert_eq!(placement(least - 1.0, cell), Placement::Below);
    assert_eq!(placement(500.0, cell), Placement::Below);
    // 60 columns of the terminal's cell, and the panel at its narrowest, are the whole of the least width.
    assert!((least - (60.0 * cell + SIDE_EXTRA + SIDE_PANEL_MIN)).abs() < 1.0);
    // A bigger font needs a wider pane.
    assert!(side_terminal_min(10.0) > side_terminal_min(8.4));
}

#[test]
fn settings_convert_to_the_core_and_back() {
    let c = HdlcConfig { fcs: Fcs::Fcs32, address_control: true, escape_control_chars: true, max_frame: 1500 };
    let core = core_hdlc(&c);
    assert_eq!(
        core,
        CoreHdlc { fcs: CoreFcs::Fcs32, address_control: true, escape_control_chars: true, max_frame: 1500 }
    );
    assert_eq!(model_hdlc(&core), c);
    for (a, b) in [(Fcs::None, CoreFcs::None), (Fcs::Fcs16, CoreFcs::Fcs16)] {
        assert_eq!(core_hdlc(&HdlcConfig { fcs: a, ..c.clone() }).fcs, b);
    }
}

#[test]
fn the_panel_loads_the_remembered_settings_once_and_a_running_mode_wins() {
    let saved = settings::HdlcSettings {
        config: HdlcConfig { fcs: Fcs::None, ..HdlcConfig::default() },
        chunk: 512,
        gap_ms: 5,
        format: HdlcFormat::Text,
    };
    let mut s = HdlcState::default();
    s.load(&saved, None);
    assert_eq!((s.config.fcs, s.chunk, s.gap_ms, s.format), (Fcs::None, 512, 5, HdlcFormat::Text));
    s.chunk = 9;
    s.load(&settings::HdlcSettings::default(), None);
    assert_eq!(s.chunk, 9, "loaded once");
    let mut running = HdlcState::default();
    running.load(&saved, Some(&CoreHdlc { fcs: CoreFcs::Fcs32, ..CoreHdlc::default() }));
    assert_eq!(running.config.fcs, Fcs::Fcs32);
}

#[test]
fn settings_are_read_afresh_and_other_sections_are_kept() {
    let dir = std::env::temp_dir().join(format!("tw-app-xfer-settings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let core = Core::new(dir.clone(), std::sync::Arc::new(|_| {}));
    update_settings(&core, |s| s.recent_scripts.push("a.js".into()));
    remember_download_dir(&core, "D:\\Rx");
    update_settings(&core, |s| s.set_panel_height("hdlc", Some(222.4)));
    let s = load_settings(&core);
    assert_eq!(s.download_dir.as_deref(), Some("D:\\Rx"));
    assert_eq!(s.recent_scripts, ["a.js"]);
    assert_eq!(s.panel_height("hdlc", 0.0), 222.0);
    assert_eq!(download_dir(&core), "D:\\Rx");
    // The file is camelCase JSON as 0.3.2's keys were.
    let text = std::fs::read_to_string(dir.join("settings.json")).unwrap();
    assert!(text.contains("\"downloadDir\"") && text.contains("\"panelHeight\""), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn paths_split_join_and_never_overwrite() {
    assert_eq!(parent_dir("C:\\a\\b.bin"), Some("C:\\a"));
    assert_eq!(parent_dir("/x/y/z"), Some("/x/y"));
    assert_eq!(parent_dir("b.bin"), None);
    assert_eq!(join_path("C:\\a", "r.bin"), "C:\\a\\r.bin");
    assert_eq!(join_path("/srv/me/", "r.bin"), "/srv/me/r.bin");
    assert_eq!(join_path("/srv/me", "r.bin"), "/srv/me/r.bin");
    let dir = std::env::temp_dir().join(format!("tw-app-unique-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(unique_in(&dir, "r.bin"), dir.join("r.bin"));
    std::fs::write(dir.join("r.bin"), b"1").unwrap();
    assert_eq!(unique_in(&dir, "r.bin"), dir.join("r (1).bin"));
    std::fs::write(dir.join("r (1).bin"), b"1").unwrap();
    assert_eq!(unique_in(&dir, "r.bin"), dir.join("r (2).bin"));
    std::fs::write(dir.join("noext"), b"1").unwrap();
    assert_eq!(unique_in(&dir, "noext"), dir.join("noext (1)"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_menu_lists_every_protocol_the_way_0_3_2_did() {
    assert_eq!(SEND_PROTOCOLS.map(protocol_name), ["ZMODEM", "YMODEM", "XMODEM", "XMODEM-1K"]);
    assert_eq!(RECEIVE_PROTOCOLS.map(protocol_name), ["ZMODEM", "YMODEM", "XMODEM"]);
    assert!(
        is_batch(Protocol::Zmodem)
            && is_batch(Protocol::Ymodem)
            && !is_batch(Protocol::Xmodem)
            && !is_batch(Protocol::Xmodem1k)
    );
    for p in SEND_PROTOCOLS {
        assert!(!t(hint_key(p, true)).starts_with("transfer."), "{p:?}");
    }
    for p in RECEIVE_PROTOCOLS {
        assert!(!t(hint_key(p, false)).starts_with("transfer."), "{p:?}");
    }
}
