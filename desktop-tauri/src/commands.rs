//! 服务器地址配置：保存到 app_data_dir/server-url.txt。
//! 默认回退到本机 gateway（127.0.0.1:8080），教师可在设置里改成学校服务器。

use std::{env, fs, path::PathBuf};

use tauri::{AppHandle, Manager};

const DEFAULT_URL: &str = "http://127.0.0.1:8080";

fn server_url_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("server-url.txt"))
        .map_err(|e| e.to_string())
}

/// 返回已配置的服务器地址；首次启动返回默认本机 gateway。
#[tauri::command]
pub fn server_url(app: AppHandle) -> Result<String, String> {
    if let Ok(url) = env::var("SHARING_SERVER_URL") {
        if !url.trim().is_empty() {
            return Ok(url.trim().trim_end_matches('/').to_owned());
        }
    }
    let path = server_url_path(&app)?;
    match fs::read_to_string(path) {
        Ok(content) if !content.trim().is_empty() => {
            Ok(content.trim().trim_end_matches('/').to_owned())
        }
        _ => Ok(DEFAULT_URL.to_owned()),
    }
}

/// 保存服务器地址。前端下次请求即生效（api.ts 缓存地址，故写后需重启应用）。
#[tauri::command]
pub fn set_server_url(app: AppHandle, url: String) -> Result<(), String> {
    let url = url.trim().trim_end_matches('/').to_owned();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("服务器地址必须以 http:// 或 https:// 开头".to_owned());
    }
    let path = server_url_path(&app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(path, url).map_err(|e| e.to_string())
}
