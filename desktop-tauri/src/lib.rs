//! Tauri 桌面壳：只负责窗口与「服务器地址」配置，业务逻辑全在 Web 控制台 + 服务端。
//! 前端在浏览器里走 /api 相对路径（Vite 代理）；打包后由 api.ts 通过 server_url 命令
//! 取到学校 gateway 地址（如 http://10.0.0.5:8080），再拼出完整 URL。

mod commands;

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::server_url,
            commands::set_server_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
