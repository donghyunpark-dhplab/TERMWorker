//! Words every screen uses: buttons, the four link states, kind names and the failures that reach a toast.

use super::Area;

pub const AREA: Area =
    Area { name: "common", prefixes: &["common.", "kind.", "state.", "error.", "toast."], ko: KO, en: EN };

const KO: &[(&str, &str)] = &[
    ("common.seconds", "{n}초"),
    ("common.minutes", "{m}분"),
    ("common.minutes_seconds", "{m}분 {s}초"),
    ("common.hours", "{h}시간"),
    ("common.hours_minutes", "{h}시간 {m}분"),
    ("common.btn_cancel", "취소"),
    ("common.btn_close", "닫기"),
    ("common.btn_delete", "삭제"),
    ("common.btn_new_session", "새 세션"),
    ("common.shortcut_tip", "{action} ({key})"),
    ("kind.serial", "시리얼"),
    ("kind.serial_port", "시리얼 포트"),
    ("state.connecting", "연결하는 중"),
    ("state.connected", "연결됨"),
    ("state.reconnecting", "다시 연결하는 중"),
    ("state.disconnected", "연결 끊김"),
    ("error.save_sessions", "세션을 저장하지 못했습니다 · {reason}"),
    ("error.read_sessions", "저장된 세션을 읽지 못했습니다 · {reason}"),
    ("error.paste", "클립보드를 읽지 못했습니다 · {reason}"),
    ("toast.open_folder", "폴더 열기"),
    ("toast.dismiss", "닫기"),
];

const EN: &[(&str, &str)] = &[
    ("common.seconds", "{n} s"),
    ("common.minutes", "{m} min"),
    ("common.minutes_seconds", "{m} min {s} s"),
    ("common.hours", "{h} h"),
    ("common.hours_minutes", "{h} h {m} min"),
    ("common.btn_cancel", "Cancel"),
    ("common.btn_close", "Close"),
    ("common.btn_delete", "Delete"),
    ("common.btn_new_session", "New session"),
    ("common.shortcut_tip", "{action} ({key})"),
    ("kind.serial", "Serial"),
    ("kind.serial_port", "Serial port"),
    ("state.connecting", "Connecting"),
    ("state.connected", "Connected"),
    ("state.reconnecting", "Reconnecting"),
    ("state.disconnected", "Disconnected"),
    ("error.save_sessions", "Could not save the sessions · {reason}"),
    ("error.read_sessions", "Could not read the saved sessions · {reason}"),
    ("error.paste", "Could not read the clipboard · {reason}"),
    ("toast.open_folder", "Open folder"),
    ("toast.dismiss", "Dismiss"),
];
