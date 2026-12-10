//! Scripts: the Script menu of the status bar, the output panel and the questions a script asks.

use super::Area;

pub const AREA: Area = Area { name: "script", prefixes: &["script."], ko: KO, en: EN };

const KO: &[(&str, &str)] = &[
    ("script.btn_script", "스크립트"),
    ("script.tip", "이 탭에서 JavaScript 파일을 실행합니다"),
    ("script.tip_running", "실행 중: {names}"),
    ("script.menu_run", "스크립트 실행…"),
    ("script.run_hint_tab", "스크립트의 탭: {tab}"),
    ("script.run_hint_none", "탭 없음: 스크립트가 세션을 직접 엽니다"),
    ("script.recent", "최근"),
    ("script.forget_tip", "목록에서 제거"),
    ("script.running", "실행 중"),
    ("script.stop_item", "{name} 중지"),
    ("script.show_output", "출력 보기"),
    ("script.hide_output", "출력 숨기기"),
    ("script.pick_title", "스크립트 실행"),
    ("script.panel_title", "스크립트 출력"),
    ("script.hide_tip", "숨기기"),
    ("script.empty", "ui.print() 출력과 오류가 여기에 표시됩니다"),
    ("script.finished", "✔ {name} 끝남 ({took})"),
    ("script.stopped", "■ {name} 중지됨 ({took} 후)"),
    ("script.failed", "✖ {name} 실패 ({took} 후)"),
    ("script.dialog_title", "스크립트"),
    ("script.file_open_title", "파일 열기"),
    ("script.folder_open_title", "폴더 열기"),
    ("script.file_save_title", "파일 저장"),
    ("script.resize_tip", "끌어서 높이를 바꿉니다"),
];

const EN: &[(&str, &str)] = &[
    ("script.btn_script", "Script"),
    ("script.tip", "Run a JavaScript file against this tab"),
    ("script.tip_running", "Running: {names}"),
    ("script.menu_run", "Run script…"),
    ("script.run_hint_tab", "The script's tab: {tab}"),
    ("script.run_hint_none", "No tab: the script opens its own sessions"),
    ("script.recent", "Recent"),
    ("script.forget_tip", "Remove from the list"),
    ("script.running", "Running"),
    ("script.stop_item", "Stop {name}"),
    ("script.show_output", "Show output"),
    ("script.hide_output", "Hide output"),
    ("script.pick_title", "Run script"),
    ("script.panel_title", "Script output"),
    ("script.hide_tip", "Hide"),
    ("script.empty", "Output of ui.print() and errors appear here"),
    ("script.finished", "✔ {name} finished ({took})"),
    ("script.stopped", "■ {name} stopped after {took}"),
    ("script.failed", "✖ {name} failed after {took}"),
    ("script.dialog_title", "Script"),
    ("script.file_open_title", "Open file"),
    ("script.folder_open_title", "Open folder"),
    ("script.file_save_title", "Save file"),
    ("script.resize_tip", "Drag to change the height"),
];
