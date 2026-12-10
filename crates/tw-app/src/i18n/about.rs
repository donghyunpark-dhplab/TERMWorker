//! The About window (G-12 "TermWorker 정보") and its third-party licences row (G-33 "서드파티 라이선스").
//! The 0.3.2 content: tagline, six feature lines, a note. The product name, licence, website and e-mail
//! are the same in both languages and are in `crate::about`.

use super::Area;

pub const AREA: Area = Area { name: "about", prefixes: &["about."], ko: KO, en: EN };

const KO: &[(&str, &str)] = &[
    ("about.title", "TermWorker 정보"),
    ("about.btn_open", "TermWorker 정보"),
    ("about.open_tip", "TermWorker 정보"),
    ("about.version", "버전 {version}"),
    ("about.tagline", "보드, 모뎀, 라우터를 다루는 사람을 위한 터미널입니다."),
    ("about.f1_title", "시리얼, SSH, Telnet, Raw TCP"),
    ("about.f1_text", "쓰는 콘솔을 모두 탭으로 엽니다. 세션을 저장해 두고, 한 줄로 빠르게 연결합니다."),
    ("about.f2_title", "USB 시리얼에 맞춘 동작"),
    ("about.f2_text", "어댑터를 뽑았다 꽂으면 스스로 다시 연결합니다. Break, DTR/RTS, 흐름 제어를 지원합니다."),
    ("about.f3_title", "X/Y/ZMODEM 파일 주고받기"),
    ("about.f3_text", "어떤 연결에서든 보내고 받습니다. U-Boot도 됩니다. sz나 rz를 실행하면 ZMODEM이 저절로 시작합니다."),
    ("about.f4_title", "HDLC 프레임"),
    ("about.f4_text", "FCS-16/32를 쓰는 RFC 1662 프레임을 옆 패널에 보여 주고, 콘솔 글자는 터미널에 그대로 둡니다."),
    ("about.f5_title", "읽기 좋은 로그"),
    ("about.f5_text", "원본, 일반 텍스트, 줄마다 밀리초 시각을 붙인 텍스트 중에서 고릅니다."),
    ("about.f6_title", "한글과 CJK"),
    ("about.f6_text", "넓은 글자를 바르게 그립니다. UTF-8, CP949, GB18030, Big5 등을 탭마다 바꿀 수 있습니다."),
    ("about.note", "Windows와 Linux에서 씁니다. 비밀번호와 패스프레이즈는 디스크에 쓰지 않습니다. 파일 주고받기와 HDLC는 직접 구현했습니다."),
    ("about.license", "라이선스"),
    ("about.copyright", "저작권"),
    ("about.website", "웹사이트"),
    ("about.support", "문의"),
    ("about.third_party", "서드파티 라이선스"),
    ("about.btn_open_file", "열기"),
    ("about.notices_missing_tip", "THIRD-PARTY-NOTICES.txt를 찾지 못해 열 수 없습니다"),
    ("about.notices_not_found", "THIRD-PARTY-NOTICES.txt를 찾지 못했습니다. 찾아본 곳:"),
];

const EN: &[(&str, &str)] = &[
    ("about.title", "About TermWorker"),
    ("about.btn_open", "About TermWorker"),
    ("about.open_tip", "About TermWorker"),
    ("about.version", "Version {version}"),
    ("about.tagline", "The terminal for people who bring up boards, modems and routers."),
    ("about.f1_title", "Serial, SSH, Telnet, raw TCP"),
    ("about.f1_text", "Every console you use, in tabs. Saved sessions and one-line quick connect."),
    ("about.f2_title", "Built for USB-serial"),
    ("about.f2_text", "Reconnects by itself when an adapter is unplugged and plugged back in. Break, DTR/RTS and flow control."),
    ("about.f3_title", "X/Y/ZMODEM"),
    ("about.f3_text", "Send and receive over any connection, U-Boot included. ZMODEM starts on its own when you run sz or rz."),
    ("about.f4_title", "HDLC frames"),
    ("about.f4_text", "RFC 1662 framing with FCS-16/32. Frames go to a side panel while console text stays in the terminal."),
    ("about.f5_title", "Logs you can read"),
    ("about.f5_text", "Raw, plain text, or text with a millisecond timestamp on every line."),
    ("about.f6_title", "Korean and CJK"),
    ("about.f6_text", "Wide characters drawn correctly. UTF-8, CP949, GB18030, Big5 and more, switchable per tab."),
    ("about.note", "Windows and Linux. Passwords and passphrases are never written to disk. File transfer and HDLC are implemented in-house."),
    ("about.license", "License"),
    ("about.copyright", "Copyright"),
    ("about.website", "Website"),
    ("about.support", "Support"),
    ("about.third_party", "Third-party licenses"),
    ("about.btn_open_file", "Open"),
    ("about.notices_missing_tip", "THIRD-PARTY-NOTICES.txt was not found, so it cannot be opened"),
    ("about.notices_not_found", "THIRD-PARTY-NOTICES.txt was not found. Looked in:"),
];
