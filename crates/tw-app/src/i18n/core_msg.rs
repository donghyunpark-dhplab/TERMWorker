//! The messages `tw-core` makes (status lines, notices, errors): the core gives an id and values
//! ([`tw_core::Msg`]), this area gives the words. The English table is the core's own ([`tw_core::msg::EN`]);
//! the Korean table is here. A test renders every id in Korean and finds no English word left.

use tw_core::Msg;

use super::Area;

pub const AREA: Area = Area { name: "core_msg", prefixes: &["msg."], ko: KO, en: tw_core::msg::EN };

/// The message in the language of the screens. A value that is a message itself is rendered too.
pub fn render(m: &Msg) -> String {
    m.render(&|id| super::lookup(super::current(), id).map(str::to_string))
}

const KO: &[(&str, &str)] = &[
    ("msg.text", "{text}"),
    // reasons
    ("msg.timed_out", "시간이 초과되었습니다"),
    ("msg.os_error", "{reason} (OS 오류 {code})"),
    ("msg.io_refused", "연결이 거부되었습니다"),
    ("msg.io_reset", "상대 호스트가 연결을 끊었습니다"),
    ("msg.io_aborted", "연결이 중단되었습니다"),
    ("msg.io_not_connected", "연결되어 있지 않습니다"),
    ("msg.io_addr_unavailable", "주소를 사용할 수 없습니다"),
    ("msg.io_host_unreachable", "호스트에 닿을 수 없습니다"),
    ("msg.io_network_unreachable", "네트워크에 닿을 수 없습니다"),
    ("msg.io_network_down", "네트워크가 꺼져 있습니다"),
    ("msg.io_closed", "연결이 닫혔습니다"),
    ("msg.io_closed_unexpectedly", "연결이 갑자기 닫혔습니다"),
    ("msg.io_not_found", "찾을 수 없습니다"),
    ("msg.io_permission_denied", "권한이 없습니다"),
    ("msg.file_not_found", "파일을 찾을 수 없습니다"),
    ("msg.permission_denied", "권한이 없습니다"),
    ("msg.file_exists", "이미 있는 파일입니다"),
    ("msg.io_error", "입출력 오류 (OS 오류 {code})"),
    // TCP, Telnet, SSH
    ("msg.connecting", "{target}에 연결하는 중…"),
    ("msg.connect_failed", "{target}에 연결하지 못했습니다: {reason}"),
    ("msg.connection_lost", "연결이 끊겼습니다: {reason}"),
    ("msg.closed_by_remote", "상대 호스트가 연결을 닫았습니다"),
    ("msg.ssh_host_key_refused", "호스트 키를 받아들이지 않아 연결을 닫았습니다."),
    ("msg.ssh_handshake_failed", "{target}과(와) SSH 핸드셰이크에 실패했습니다: {reason}"),
    ("msg.ssh_no_key_file", "개인 키 파일을 고르지 않았습니다."),
    ("msg.ssh_key_encrypted", "개인 키가 암호화되어 있습니다. 키 암호를 입력하세요."),
    ("msg.ssh_key_load_failed", "개인 키 {path}을(를) 읽지 못했습니다: {reason}"),
    ("msg.ssh_auth_failed", "{user}@{host} 인증에 실패했습니다"),
    ("msg.ssh_channel_failed", "세션 채널을 열지 못했습니다: {reason}"),
    ("msg.ssh_pty_failed", "PTY 요청에 실패했습니다: {reason}"),
    ("msg.ssh_shell_failed", "셸 요청에 실패했습니다: {reason}"),
    ("msg.ssh_shell_exited", "원격 셸이 종료 코드 {code}(으)로 끝났습니다"),
    (
        "msg.ssh_host_key_changed",
        "경고: {host}:{port}의 호스트 키가 바뀌었습니다. 중간자 공격일 수 있습니다.\r\n서버를 정상적으로 다시 설치했다면 {file}의 {line}번째 줄을 지우고 다시 연결하세요.",
    ),
    ("msg.ssh_host_key_save_failed", "호스트 키를 저장하지 못했습니다: {reason}"),
    ("msg.ssh_no_common_algo", "{target}: 보드와 TermWorker가 함께 쓸 수 있는 SSH {kind} 방식이 없습니다. 옛 기기라면 이 세션의 SSH 설정에서 \"옛 기기 호환(옛 SSH 알고리즘)\"을 켜세요."),
    ("msg.ssh_kind_kex", "키 교환"),
    ("msg.ssh_kind_cipher", "암호"),
    ("msg.ssh_kind_mac", "MAC"),
    ("msg.ssh_kind_host_key", "호스트 키"),
    ("msg.ssh_kind_compression", "압축"),
    // ---- 보드에 올리기
    ("msg.upload_not_ssh", "보드에 올리기는 SSH 세션에서만 쓸 수 있습니다"),
    ("msg.upload_running", "이 탭에서 올리기가 이미 실행 중입니다"),
    ("msg.upload_stopped", "중지했습니다"),
    ("msg.upload_no_match", "{pattern}에 맞는 PC 파일이 없습니다"),
    ("msg.upload_bad_name", "파일 이름 \"{name}\"은(는) scp로 보낼 수 없습니다"),
    (
        "msg.upload_file_needs_one",
        "명령의 {name}은(는) PC 파일이 정확히 하나일 때만 쓸 수 있습니다(이번에는 {count}개). {other}를 쓰세요.",
    ),
    ("msg.upload_before_n", "올리기 전 {n}"),
    ("msg.upload_after_n", "올린 뒤 {n}"),
    ("msg.upload_step_failed", "{step}단계가 실패했습니다({reason})"),
    ("msg.upload_exit_code", "종료 코드 {code}"),
    ("msg.upload_signal", "신호 {signal}로 끝남"),
    ("msg.upload_exec_refused", "보드가 명령 실행을 거부했습니다"),
    (
        "msg.upload_no_exit_status",
        "보드가 종료 코드를 보내지 않고 채널을 닫아서 결과를 알 수 없습니다(실패로 처리)",
    ),
    ("msg.upload_no_scp", "보드에 scp가 없습니다. 보드에 scp를 설치하거나 다른 방법으로 파일을 옮기세요."),
    ("msg.upload_scp_error", "보드가 파일을 받지 않았습니다: {text}. {dir} 폴더가 있고 쓸 수 있는지 확인하세요."),
    ("msg.upload_scp_failed", "올리기에 실패했습니다({reason}): {text}"),
    // serial
    ("msg.serial_opening", "{port}을(를) 여는 중…"),
    ("msg.serial_open_failed", "{port}을(를) 열지 못했습니다: {reason}"),
    ("msg.serial_not_found", "포트를 찾을 수 없습니다"),
    ("msg.serial_in_use", "다른 프로그램이 포트를 사용 중입니다"),
    (
        "msg.serial_no_permission",
        "권한이 없습니다. 사용자를 \"dialout\" 그룹에 추가한 뒤({command}) 로그아웃했다가 다시 로그인하세요",
    ),
    ("msg.serial_unplugged", "기기가 뽑혔습니다"),
    ("msg.serial_link_lost", "연결이 끊겼습니다 ({reason})"),
    ("msg.serial_disconnected", "{port} · {reason}"),
    ("msg.serial_waiting", "{port}: {reason}. 다시 연결되기를 기다리는 중…"),
    ("msg.serial_reconnected", "{settings} (다시 연결됨)"),
    ("msg.serial_stalled", "보내기가 멈췄습니다. 흐름 제어(CTS/XON) 설정을 확인하세요."),
    (
        "msg.serial_shared",
        "{port}이(가) {programs}에서도 열려 있습니다. 받는 데이터가 프로그램끼리 나뉘니 다른 쪽을 닫으세요.",
    ),
    ("msg.serial_bad_settings", "어댑터가 이 설정(통신 속도, 프레임, 흐름 제어)을 지원하지 않습니다 (OS 오류 {code})"),
    ("msg.os_device_not_found", "기기를 찾을 수 없습니다 (OS 오류 {code})"),
    ("msg.os_access_denied", "접근이 거부되었습니다 (OS 오류 {code})"),
    ("msg.os_invalid_handle", "잘못된 핸들입니다 (OS 오류 {code})"),
    ("msg.os_device_stopped", "기기가 응답하지 않습니다 (OS 오류 {code})"),
    ("msg.os_invalid_parameter", "잘못된 매개변수입니다 (OS 오류 {code})"),
    ("msg.os_timed_out", "시간이 초과되었습니다 (OS 오류 {code})"),
    ("msg.os_aborted", "작업이 중단되었습니다 (OS 오류 {code})"),
    ("msg.os_system_error", "시스템 오류 (OS 오류 {code})"),
    // session
    ("msg.no_session", "세션 {id}이(가) 없습니다"),
    ("msg.not_connected", "세션이 연결되어 있지 않습니다"),
    ("msg.session_closed", "세션이 닫혔습니다"),
    ("msg.unknown_signal", "알 수 없는 신호입니다: {signal}"),
    ("msg.unknown_encoding", "알 수 없는 문자 인코딩입니다: {label}"),
    ("msg.no_host_key_question", "답을 기다리는 호스트 키 질문이 없습니다"),
    ("msg.attempt_ended", "연결 시도가 이미 끝났습니다"),
    ("msg.log_open_failed", "로그 파일 {path}을(를) 열지 못했습니다: {reason}"),
    ("msg.logging_stopped", "로그 기록을 중지했습니다: {reason}"),
    ("msg.transfer_running", "이 세션에서 파일을 주고받는 중입니다"),
    ("msg.transfer_start_failed", "파일 주고받기를 시작하지 못했습니다: {reason}"),
    ("msg.hdlc_off", "HDLC 모드가 꺼져 있습니다"),
    ("msg.hdlc_transfer_running", "이 세션에서 파일을 주고받는 중입니다"),
    ("msg.hdlc_bad_frame_size", "프레임 크기는 1에서 65536 바이트 사이여야 합니다"),
    ("msg.hdlc_sending", "파일을 이미 HDLC 프레임으로 보내는 중입니다"),
    ("msg.read_failed", "{path}을(를) 읽지 못했습니다: {reason}"),
    ("msg.hdlc_start_failed", "보내기를 시작하지 못했습니다: {reason}"),
    ("msg.hdlc_session_closed", "세션이 닫혔습니다"),
    ("msg.create_failed", "{path}을(를) 만들지 못했습니다: {reason}"),
    ("msg.hdlc_save_stopped", "프레임 기록을 중지했습니다: {reason}"),
    // core calls
    ("msg.send_none", "보낼 파일을 하나 이상 고르세요"),
    ("msg.not_a_file", "파일이 아닙니다: {path}"),
    ("msg.xmodem_one_file", "XMODEM은 파일을 한 번에 하나씩 보냅니다. 여러 개는 YMODEM이나 ZMODEM을 쓰세요"),
    ("msg.receive_no_dest", "받은 파일을 둘 폴더를 고르세요"),
    ("msg.folder_unusable", "폴더 {path}을(를) 쓸 수 없습니다: {reason}"),
    ("msg.no_documents_dir", "문서 폴더를 찾지 못했습니다"),
    ("msg.no_download_dir", "다운로드 폴더를 찾지 못했습니다"),
    // file transfer
    ("msg.xfer_cancelled", "취소했습니다"),
    ("msg.xfer_remote_cancelled", "상대가 취소했습니다"),
    ("msg.xfer_timeout", "상대의 응답을 기다리다 시간이 초과되었습니다"),
    ("msg.xfer_link_closed", "연결이 닫혔습니다"),
    ("msg.xfer_file_error", "{path} · {reason}"),
    ("msg.xfer_xmodem_one_file", "XMODEM은 파일을 정확히 하나만 보냅니다"),
    ("msg.xfer_too_many_retries", "너무 여러 번 다시 시도했습니다. 받는 쪽이 블록을 계속 거부합니다"),
    ("msg.xfer_no_end_ack", "받는 쪽이 파일의 끝을 확인하지 않았습니다"),
    ("msg.xfer_name_too_long", "YMODEM에 쓰기에는 파일 이름이 너무 깁니다: {name}"),
    ("msg.xfer_lost_sync", "보내는 쪽과 블록 동기가 맞지 않습니다"),
    ("msg.xfer_too_many_errors", "오류가 연달아 너무 많이 났습니다"),
    ("msg.xfer_expected_header", "YMODEM 헤더 블록이 와야 합니다"),
    ("msg.xfer_receiver_aborted", "받는 쪽이 파일을 중단했습니다"),
    ("msg.xfer_receiver_refused", "받는 쪽이 파일을 거부했습니다"),
    ("msg.xfer_sender_ended", "파일이 다 오기 전에 보내는 쪽이 세션을 끝냈습니다"),
    ("msg.xfer_no_progress", "1분 동안 진전이 없습니다. 회선에 오류가 너무 많습니다"),
    // session state
    ("msg.waiting_password", "비밀번호 입력을 기다리는 중…"),
    ("msg.cancelled", "취소함"),
    ("msg.cancelled_retry", "취소했습니다. 다시 시도하려면 Enter를 누르세요."),
    ("msg.auth_retry", "인증에 실패했습니다. 다시 시도하세요."),
    ("msg.hdlc_saved", "HDLC 프레임 내용 {frames}개({size})를 기록했습니다 → {path}"),
    ("msg.connected", "연결됨"),
    ("msg.connected_to", "연결됨 · {target}"),
    ("msg.reconnecting", "연결이 끊겼습니다. 다시 연결하는 중…"),
    ("msg.disconnected", "연결 끊김"),
    ("msg.press_enter", "다시 연결하려면 Enter를 누르세요."),
    ("msg.files_count", "파일 {n}개"),
    ("msg.transfer_sent", "{what}({size})을(를) {time} 만에 보냈습니다 · {protocol}"),
    ("msg.transfer_received", "{what}({size})을(를) {time} 만에 받았습니다 · {protocol}"),
    ("msg.transfer_cancelled_after", "{size}를 주고받은 뒤 취소했습니다."),
    ("msg.transfer_cancelled", "{protocol} 파일 주고받기를 취소했습니다"),
    ("msg.transfer_failed", "{protocol} 파일 주고받기에 실패했습니다: {reason}"),
    // files and scripts
    ("msg.write_failed", "{path}에 쓰지 못했습니다: {reason}"),
    ("msg.not_sim_file", "시뮬레이터 파일이 아닙니다: {path}"),
    ("msg.script_start_failed", "스크립트를 시작하지 못했습니다: {reason}"),
    // TFTP server
    ("msg.tftp_folder_missing", "폴더가 없습니다: {path}"),
    ("msg.tftp_bad_ip", "IP 주소가 아닙니다: {text}"),
    ("msg.tftp_start_failed", "TFTP 서버를 시작하지 못했습니다: {reason}"),
    ("msg.tftp_alt_port", "1023보다 큰 포트(예: 6969, U-Boot에서는 setenv tftpdstp 6969)"),
    ("msg.tftp_low_port", "Linux에서 포트 {port}은(는) 추가 권한이 필요합니다. {alt}를 쓰세요."),
    (
        "msg.tftp_low_port_setcap",
        "Linux에서 포트 {port}은(는) 추가 권한이 필요합니다. {alt}를 쓰거나, 다음 명령으로 TermWorker 도우미에 포트 69를 허용하세요: sudo setcap cap_net_bind_service=+ep '{exe}'. .deb 패키지로 설치하면 이 설정이 자동으로 됩니다.",
    ),
    (
        "msg.tftp_port_in_use",
        "포트 {port}을(를) 이미 쓰고 있습니다. 다른 TFTP 서버일 수 있습니다. 그것을 닫거나 {alt}를 쓰세요.",
    ),
    (
        "msg.tftp_port_reserved",
        "포트 {port}을(를) 다른 프로그램이 쓰고 있거나 예약되어 있습니다. 그것을 닫거나 {alt}를 쓰세요.",
    ),
    ("msg.tftp_listen_failed", "포트 {port}을(를) 열지 못했습니다: {reason}"),
    ("msg.tftp_no_reason", "이유를 알려 주지 않았습니다"),
    ("msg.tftp_device_cancelled", "보드가 취소했습니다: {reason}"),
    ("msg.tftp_leaves_folder", "접근할 수 없습니다: 이름이 TFTP 폴더 밖을 가리킵니다"),
    ("msg.tftp_not_plain", "접근할 수 없습니다: 일반 파일 이름이 아닙니다"),
    ("msg.tftp_no_file_name", "파일 이름이 없습니다"),
    ("msg.tftp_network_error", "네트워크 오류: {reason}"),
    ("msg.tftp_stopped", "TFTP 서버가 중지되었습니다"),
    ("msg.tftp_timed_out", "시간이 초과되었습니다. 보드가 응답하지 않습니다"),
    ("msg.tftp_file_not_found", "파일을 찾을 수 없습니다"),
    ("msg.tftp_read_failed", "파일을 읽지 못했습니다: {reason}"),
    ("msg.tftp_open_failed", "파일을 열지 못했습니다: {reason}"),
    ("msg.tftp_mkdir_failed", "폴더를 만들지 못했습니다: {reason}"),
    ("msg.tftp_create_failed", "파일을 만들지 못했습니다: {reason}"),
    ("msg.tftp_write_failed", "파일에 쓰지 못했습니다: {reason}"),
    ("msg.tftp_save_failed", "파일을 저장하지 못했습니다: {reason}"),
    ("msg.tftp_uploads_off", "TermWorker의 TFTP 서버가 파일 받기를 꺼 두었습니다"),
    ("msg.tftp_file_exists", "이미 있는 파일입니다"),
    ("msg.tftp_block_too_big", "합의한 것보다 큰 블록입니다"),
    // network adapters
    ("msg.netcfg_bad_ip", "IPv4 주소가 아닙니다: {text}"),
    ("msg.netcfg_bad_prefix", "프리픽스 길이는 1에서 30 사이여야 합니다 (24 = 255.255.255.0)"),
    ("msg.netcfg_bad_addr", "{addr}은(는) 어댑터 주소로 쓸 수 없습니다"),
    ("msg.netcfg_network_address", "{addr}/{prefix}은(는) 네트워크 주소 또는 브로드캐스트 주소입니다. 다른 호스트 번호를 고르세요"),
    ("msg.netcfg_gateway_off", "게이트웨이 {gateway}은(는) {addr}/{prefix} 안에 있지 않습니다"),
    ("msg.netcfg_uac_cancelled", "취소되었습니다. Windows가 관리자 권한을 받지 못했습니다"),
    ("msg.netcfg_elevate_failed", "netsh를 관리자 권한으로 실행하지 못했습니다 (오류 {code})"),
    ("msg.netcfg_elevate_failed_plain", "netsh를 관리자 권한으로 실행하지 못했습니다"),
    ("msg.netcfg_unknown_adapter", "알 수 없는 어댑터입니다: {id}"),
    ("msg.netcfg_needs_nm", "주소를 바꾸려면 NetworkManager(nmcli)가 필요한데 설치되어 있지 않습니다"),
    ("msg.netcfg_nmcli_failed", "nmcli: {reason}"),
    ("msg.netcfg_nmcli_exit", "nmcli가 실패했습니다 ({status})"),
    ("msg.netcfg_not_wifi", "{id}은(는) Wi-Fi 네트워크에 연결되어 있지 않습니다"),
    ("msg.netcfg_with_detail", "{what}: {detail}"),
    ("msg.netcfg_not_applied", "주소가 적용되지 않았습니다"),
    ("msg.netcfg_still_not_dhcp", "어댑터가 아직 DHCP가 아닙니다"),
    ("msg.netcfg_adapter_gone", "어댑터가 없어졌습니다"),
    ("msg.netcfg_not_restored", "어댑터를 되돌리지 못했습니다"),
    ("msg.unknown_error", "알 수 없는 오류"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, placeholders, Lang};
    use std::collections::BTreeSet;
    use tw_core::msg::EN;

    /// Names the Korean texts may keep in Latin letters: products, protocols, keys, units, one word of the
    /// system ("dialout" is a group's name).
    const ALLOWED: &[&str] = &[
        "SSH",
        "PC",
        "scp",
        "Dropbear",
        "OpenSSH",
        "TFTP",
        "IP",
        "IPv4",
        "DHCP",
        "Linux",
        "Windows",
        "Wi",
        "Fi",
        "U",
        "Boot",
        "UDP",
        "TermWorker",
        "NetworkManager",
        "nmcli",
        "netsh",
        "deb",
        "setenv",
        "tftpdstp",
        "sudo",
        "setcap",
        "cap_net_bind_service",
        "cap",
        "net",
        "bind",
        "service",
        "ep",
        "PTY",
        "HDLC",
        "XMODEM",
        "YMODEM",
        "ZMODEM",
        "OS",
        "MAC",
        "CTS",
        "XON",
        "Enter",
        "dialout",
        "B",
        "KB",
        "MB",
        "GB",
        "TFTP",
        "IP",
        "IPv4",
        "DHCP",
        "Linux",
        "Windows",
        "Wi",
        "Fi",
        "U",
        "Boot",
        "UDP",
        "TermWorker",
        "NetworkManager",
        "nmcli",
        "netsh",
        "deb",
        "setenv",
        "tftpdstp",
        "sudo",
        "setcap",
        "cap_net_bind_service",
        "cap",
        "net",
        "bind",
        "service",
        "ep",
    ];

    fn ko(id: &str) -> &'static str {
        KO.iter().find(|(k, _)| *k == id).map(|(_, v)| *v).unwrap_or_else(|| panic!("no Korean text for {id}"))
    }

    /// The ASCII-letter words of `text` (letters and digits run together, as in "ZMODEM" or "id3").
    fn latin_words(text: &str) -> Vec<String> {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()))
            .map(str::to_string)
            .collect()
    }

    /// A message of every id, with each placeholder filled with a Korean mark.
    fn sample(id: &'static str) -> Msg {
        let mut m = Msg::new(id);
        for name in placeholders(ko(id)) {
            // Leaked once per test run: the names are `'static` in `Msg`.
            let name: &'static str = Box::leak(name.to_string().into_boxed_str());
            m = m.with(name, "값");
        }
        m
    }

    /// The step names inside "Step X failed" are the same words as the result window's headings.
    #[test]
    fn step_names_in_a_failure_read_like_the_window_headings() {
        for lang in [Lang::En, Lang::Ko] {
            let _lang = i18n::test_lang(lang);
            for (core, window) in [("msg.upload_before_n", "upload.before_n"), ("msg.upload_after_n", "upload.after_n")]
            {
                let from_core = render(&Msg::new(core).with_str("n", 2));
                assert_eq!(from_core, i18n::tf(window, &[("n", "2")]), "{lang:?} {core}");
            }
        }
    }

    #[test]
    fn the_core_ids_and_the_korean_table_match() {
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

    /// Every core message, rendered in Korean, has no English word but the allowed names.
    #[test]
    fn every_core_message_reads_in_korean_without_english_words() {
        let _lang = i18n::test_lang(Lang::Ko);
        for (id, _) in EN {
            let text = render(&sample(id));
            assert!(*id == "msg.ssh_kind_mac" || text.chars().any(|c| ('가'..='힣').contains(&c)), "{id}: {text}");
            for word in latin_words(&text) {
                assert!(ALLOWED.contains(&word.as_str()), "{id}: \"{word}\" in {text}");
            }
        }
    }

    #[test]
    fn a_reason_that_is_a_message_is_rendered_in_the_language_too() {
        let m = Msg::new("msg.connect_failed")
            .with("target", "10.0.0.1:23")
            .with("reason", tw_core::msg::io_error(&std::io::Error::from(std::io::ErrorKind::ConnectionRefused)));
        {
            let _lang = i18n::test_lang(Lang::En);
            assert_eq!(render(&m), "Could not connect to 10.0.0.1:23: connection refused");
        }
        let _lang = i18n::test_lang(Lang::Ko);
        assert_eq!(render(&m), "10.0.0.1:23에 연결하지 못했습니다: 연결이 거부되었습니다");
    }

    #[test]
    fn text_from_outside_is_shown_as_it_is() {
        let _lang = i18n::test_lang(Lang::Ko);
        assert_eq!(render(&Msg::text("No such file")), "No such file");
    }
}
