//! The messages `tw-model` makes (problems of a simulator rule, the words of the "Do" column, why a file
//! cannot be used): the model gives an id and values ([`tw_model::msg::Msg`]), this area gives the words.
//! The English table is the model's own ([`tw_model::msg::EN`]); the Korean table is here. A test renders every
//! id in Korean and finds no English word left.

use tw_model::msg::Msg;

use super::Area;

pub const AREA: Area = Area { name: "model_msg", prefixes: &["model."], ko: KO, en: tw_model::msg::EN };

/// The message in the language of the screens. A value that is a message itself is rendered too.
pub fn render(m: &Msg) -> String {
    m.render(&|id| super::lookup(super::current(), id).map(str::to_string))
}

const KO: &[(&str, &str)] = &[
    ("model.text", "{text}"),
    ("model.file_not_found", "파일을 찾을 수 없습니다"),
    ("model.permission_denied", "권한이 없습니다"),
    // files
    ("model.read_failed", "{path}을(를) 읽지 못했습니다: {reason}"),
    ("model.write_failed", "{path}에 쓰지 못했습니다: {reason}"),
    ("model.replace_failed", "{path}을(를) 바꾸지 못했습니다: {reason}"),
    ("model.not_sim_file", "시뮬레이터 파일이 아닙니다: {path}"),
    ("model.not_sim_json", "시뮬레이터 파일이 아닙니다 (JSON): {reason}"),
    ("model.not_sim_rules", "시뮬레이터 파일이 아닙니다: \"rules\" 목록이 없습니다"),
    ("model.sim_version", "시뮬레이터 파일 버전 {version}은(는) 지원하지 않습니다 (이 TermWorker는 버전 1을 읽습니다)"),
    ("model.sim_unknown_action", "동작 {at}: 알 수 없는 종류 {type}"),
    ("model.open_failed", "{path}\n\n{reason}"),
    ("model.fix_rules_first", "먼저 규칙을 고치세요.\n\n{reason}"),
    ("model.rule_problem", "규칙 {n}번: {problem}"),
    ("model.corrupt", "{path}이(가) 손상되었습니다 ({why}). {backup}에 보관했습니다"),
    ("model.corrupt_no_backup", "{path}이(가) 손상되었습니다 ({why}). 백업하지 못했습니다: {reason}"),
    ("model.corrupt_short", "{path}이(가) 손상되었습니다: {reason}"),
    ("model.not_json_object", "JSON 객체가 아닙니다"),
    // why Start is not possible
    ("model.cannot_problem", "문제가 있는 규칙이 있습니다. 빨간색으로 표시된 칸을 고치세요"),
    ("model.cannot_problems", "문제가 {n}개 있습니다. 빨간색으로 표시된 칸을 고치세요"),
    ("model.cannot_no_rule", "먼저 규칙을 추가하세요"),
    ("model.cannot_not_connected", "탭이 연결되어 있지 않습니다"),
    // connection checks
    ("model.v_serial_port", "시리얼 포트를 고르세요."),
    ("model.v_baud_rate", "올바른 통신 속도를 입력하세요."),
    ("model.v_host", "호스트 이름이나 IP 주소를 입력하세요."),
    ("model.v_user", "사용자 이름을 입력하세요."),
    ("model.v_key_file", "개인 키 파일을 고르세요."),
    ("model.v_port", "포트는 1에서 65535 사이여야 합니다."),
    // text, hex and placeholders of a rule
    (
        "model.sim_placeholder_unknown",
        "알 수 없는 치환 {text}입니다. {examples} 또는 {last}를 쓰세요 (\"{open}\"를 쓰려면 {open2}라고 쓰세요)",
    ),
    ("model.sim_backslash_end", "끝에 \\가 있습니다. 역슬래시는 \\\\ 로 쓰세요"),
    ("model.sim_hex_escape", "\\x 뒤에는 16진 숫자 두 자리가 필요합니다. 예: \\x1B"),
    ("model.sim_unknown_escape", "알 수 없는 이스케이프 \\{char}입니다. \\r \\n \\t \\0 \\xNN \\\\ 를 쓰세요"),
    (
        "model.sim_brace_unclosed",
        "\"{open}\"에 짝이 되는 \"{close}\"가 없습니다. \"{open}\"를 쓰려면 {open2}라고 쓰세요",
    ),
    ("model.sim_brace_unpaired", "\"{brace}\"에 짝이 없습니다"),
    ("model.sim_any_byte_in_send", "?? (아무 바이트)는 패턴에서만 쓸 수 있고 보내는 내용에는 쓸 수 없습니다"),
    ("model.sim_send_not_hex", "\"{text}\"은(는) 16진 바이트가 아닙니다. 예: 01 0A FF"),
    ("model.sim_send_hex_empty", "보낼 바이트를 입력하세요. 예: 06 또는 {example}"),
    ("model.sim_pattern_hex_empty", "16진 바이트를 입력하세요. 예: AA 55 ?? 01 (??는 아무 바이트)"),
    ("model.sim_pattern_not_hex", "\"{text}\"은(는) 16진 바이트가 아닙니다 (??는 아무 바이트)"),
    ("model.sim_match_text_empty", "비교할 텍스트를 입력하세요. 예: AT\\r"),
    ("model.sim_char_name", "문자 하나, 또는 제어 문자 이름: ACK, NAK, ENQ, STX, ETX, CR, LF, ESC…"),
    ("model.sim_one_byte", "16진 바이트 하나. 예: 05 또는 0x05"),
    // checks of a rule
    ("model.sim_enter_ms", "시간(ms)을 입력하세요"),
    ("model.sim_enter_timeout", "시간 제한(ms)을 입력하세요 (0: 제한 없음)"),
    ("model.sim_enter_count", "반복 횟수를 입력하세요"),
    ("model.sim_whole_ms", "시간(ms)은 정수여야 합니다"),
    ("model.sim_whole_timeout", "시간 제한(ms)은 정수여야 합니다 (0: 제한 없음)"),
    ("model.sim_whole_count", "반복 횟수는 정수여야 합니다"),
    ("model.sim_whole_max", "최대 반복 횟수는 정수여야 합니다"),
    ("model.sim_between", "{min}에서 {max} 사이"),
    ("model.sim_loop_outside", "{name}은(는) 반복 번호입니다. 반복 안에서 쓰세요"),
    ("model.sim_loop_depth_one", "{name}에는 반복이 {n}겹 필요합니다 (여기는 1겹입니다)"),
    ("model.sim_loop_depth", "{name}에는 반복이 {n}겹 필요합니다 (여기는 {depth}겹입니다)"),
    (
        "model.sim_rx_empty",
        "여기서는 아직 받은 것이 없습니다 (시작할 때). {rx}가 비어 있습니다. 먼저 기다리기를 추가하세요",
    ),
    (
        "model.sim_rx_range",
        "{place}이(가) 범위를 벗어났습니다. 여기서 rx는 {bytes}입니다 (0 ~ {last}, 또는 -1 ~ -{len})",
    ),
    ("model.sim_one_byte_count", "1바이트"),
    ("model.sim_n_bytes", "{n}바이트"),
    ("model.sim_enter_message", "메시지를 입력하세요"),
    ("model.sim_enter_send_text", "보낼 텍스트를 입력하세요. 예: OK\\r\\n"),
    ("model.sim_nest_max", "반복은 최대 {max}겹까지 쓸 수 있습니다 ({vars})"),
    // the Do column
    ("model.sum_on_start", "시작할 때"),
    ("model.sum_send", "\"{text}\" 보내기"),
    ("model.sum_send_hex", "{hex} 보내기"),
    ("model.sum_sleep", "{ms} ms 쉬기"),
    ("model.sum_repeat", "{count}번 반복 [{inner}]"),
    ("model.sum_repeat_until", "{cond}까지 반복{max} [{inner}]"),
    ("model.sum_stopped", "중지할 때"),
    ("model.sum_received", "{pattern} 받을 때"),
    ("model.sum_max", ", 최대 {n}번"),
    ("model.sum_wait", "{pattern} 기다리기{timeout}"),
    ("model.sum_timeout", " ({n} ms)"),
    ("model.sum_log", "로그 \"{text}\""),
    ("model.sum_stop", "시뮬레이터 중지"),
    ("model.sum_nothing", "없음"),
    ("model.sum_join", "{a} · {b}"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, placeholders, Lang};
    use std::collections::BTreeSet;
    use tw_model::msg::EN;

    /// Names the Korean texts may keep in Latin letters: placeholder names of a rule, protocol and unit names,
    /// the control character names of the rule editor, the keys of the `.twsim` file, escapes.
    const ALLOWED: &[&str] = &[
        "JSON",
        "IP",
        "0A",
        "x05",
        "0x05",
        "AA",
        "FF",
        "A",
        "B",
        "i",
        "j",
        "k",
        "ms",
        "rx",
        "rules",
        "ACK",
        "NAK",
        "ENQ",
        "STX",
        "ETX",
        "CR",
        "LF",
        "ESC",
        "AT",
        "OK",
        "AA",
        "FF",
        "A",
        "B",
        "x",
        "xNN",
        "x1B",
        "r",
        "n",
        "t",
        "NN",
        "TermWorker",
        "i",
        "j",
        "k",
        "IP",
    ];

    fn ko(id: &str) -> &'static str {
        KO.iter().find(|(k, _)| *k == id).map(|(_, v)| *v).unwrap_or_else(|| panic!("no Korean text for {id}"))
    }

    fn latin_words(text: &str) -> Vec<String> {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()))
            .map(str::to_string)
            .collect()
    }

    fn sample(id: &'static str) -> Msg {
        let mut m = Msg::new(id);
        for name in placeholders(ko(id)) {
            let name: &'static str = Box::leak(name.to_string().into_boxed_str());
            m = m.with(name, "값");
        }
        m
    }

    #[test]
    fn the_model_ids_and_the_korean_table_match() {
        let en: BTreeSet<&str> = EN.iter().map(|(k, _)| *k).collect();
        let kos: BTreeSet<&str> = KO.iter().map(|(k, _)| *k).collect();
        assert_eq!(en, kos);
        for (id, en_text) in EN {
            assert_eq!(
                placeholders(en_text).into_iter().collect::<BTreeSet<_>>(),
                placeholders(ko(id)).into_iter().collect::<BTreeSet<_>>(),
                "{id}"
            );
        }
    }

    #[test]
    fn every_model_message_reads_in_korean_without_english_words() {
        let _lang = i18n::test_lang(Lang::Ko);
        for (id, _) in EN {
            let text = render(&sample(id));
            if *id != "model.text" {
                assert!(text.chars().any(|c| ('가'..='힣').contains(&c)), "{id}: {text}");
            }
            for word in latin_words(&text) {
                assert!(ALLOWED.contains(&word.as_str()), "{id}: \"{word}\" in {text}");
            }
        }
    }

    #[test]
    fn a_whole_rule_reads_in_korean() {
        use tw_model::sim::{summary_msg, Action};
        let _lang = i18n::test_lang(Lang::Ko);
        let list = vec![Action::Sleep { ms: Some(5.0) }, Action::SendText { text: "OK".into() }];
        assert_eq!(render(&summary_msg(&list)), "5 ms 쉬기 · \"OK\" 보내기");
        assert_eq!(render(&summary_msg(&[])), "없음");
    }
}
