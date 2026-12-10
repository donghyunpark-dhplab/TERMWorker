//! The file dialogs: what is said when one cannot be shown.

use super::Area;

pub const AREA: Area = Area { name: "files", prefixes: &["files."], ko: KO, en: EN };

const KO: &[(&str, &str)] = &[
    ("files.ask_text_failed", "파일 창을 열지 못했습니다. 경로를 직접 입력하세요."),
    ("files.ask_note", "파일 창 오류: {reason}"),
    ("files.ask_text", "이 시스템에는 파일 창이 없습니다. 경로를 직접 입력하세요."),
    ("files.ask_hint_file", "기존 파일의 전체 경로"),
    ("files.ask_hint_files", "기존 파일의 전체 경로 · 한 줄에 하나"),
    ("files.ask_hint_save", "저장할 파일의 전체 경로 · 폴더는 이미 있어야 합니다"),
    ("files.ask_hint_folder", "기존 폴더의 전체 경로"),
    ("files.ask_empty", "경로를 입력하세요."),
    ("files.ask_not_file", "그런 파일이 없습니다."),
    ("files.ask_not_folder", "그런 폴더가 없습니다."),
    ("files.ask_is_folder", "폴더가 아니라 파일 경로를 입력하세요."),
    ("files.ask_no_folder", "그 경로의 폴더가 없습니다."),
    ("files.btn_ok", "확인"),
    ("files.filter_all", "모든 파일"),
    ("files.filter_scripts", "스크립트 (*.js)"),
    ("files.filter_sim", "시뮬레이터 규칙 (*.twsim)"),
];

const EN: &[(&str, &str)] = &[
    ("files.ask_text_failed", "The file dialog could not open. Type the path instead."),
    ("files.ask_note", "File dialog error: {reason}"),
    ("files.ask_text", "This system has no file dialog. Type the path instead."),
    ("files.ask_hint_file", "The full path of an existing file"),
    ("files.ask_hint_files", "The full paths of existing files · one per line"),
    ("files.ask_hint_save", "The full path of the file to write · its folder must exist"),
    ("files.ask_hint_folder", "The full path of an existing folder"),
    ("files.ask_empty", "Type a path."),
    ("files.ask_not_file", "There is no such file."),
    ("files.ask_not_folder", "There is no such folder."),
    ("files.ask_is_folder", "That is a folder; type the path of a file."),
    ("files.ask_no_folder", "The folder of that path does not exist."),
    ("files.btn_ok", "OK"),
    ("files.filter_all", "All files"),
    ("files.filter_scripts", "Scripts (*.js)"),
    ("files.filter_sim", "Simulator rules (*.twsim)"),
];
