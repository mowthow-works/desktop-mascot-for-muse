// Always hide console window on Windows (both debug and release)
#![windows_subsystem = "windows"]

fn main() {
    // 共有音声ホストモード（`--speech-host`）は Tauri / WebView2 を一切初期化せずヘッドレス起動する。
    if std::env::args().any(|a| a == "--speech-host") {
        desktop_mascot_for_muse_lib::speech_host::run_speech_host_from_cli();
        return;
    }

    // 共有会話ホストモード（`--conversation-host`）も同様にヘッドレス起動する（Issue #110）。
    if std::env::args().any(|a| a == "--conversation-host") {
        desktop_mascot_for_muse_lib::conversation_host::run_conversation_host_from_cli();
        return;
    }

    // プロバイダ単位の単一インスタンス排他（Local\DesktopMascot_Instance_<provider>）と
    // 既存ウィンドウ前面化は desktop_mascot_for_muse_lib::run() 内の ipc_sync で制御する。
    desktop_mascot_for_muse_lib::run()
}
