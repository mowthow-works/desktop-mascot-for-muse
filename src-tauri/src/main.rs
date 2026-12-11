// Always hide console window on Windows (both debug and release)
#![windows_subsystem = "windows"]

fn main() {
    // プロバイダ単位の単一インスタンス排他（Local\DesktopMascot_Instance_<provider>）と
    // 既存ウィンドウ前面化は desktop_mascot_for_muse_lib::run() 内の ipc_sync で制御する。
    desktop_mascot_for_muse_lib::run()
}
