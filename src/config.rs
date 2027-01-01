use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub hactech_account: String,
    pub hactech_password: String,
    pub icloud_username: String,
    pub icloud_app_password: String,
    pub calendar_name: String,
    pub reminder_minutes: i64,
    pub dark_mode: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            hactech_account: String::new(),
            hactech_password: String::new(),
            icloud_username: String::new(),
            icloud_app_password: String::new(),
            calendar_name: "Lịch học HACTECH".to_string(),
            reminder_minutes: 15,
            dark_mode: false,
        }
    }
}

pub fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("config.json");
        }
    }
    PathBuf::from("config.json")
}

impl AppConfig {
    pub fn load() -> Self {
        let path = config_path();
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<AppConfig>(&content) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = config_path();
        let data = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Không thể serialize cấu hình: {e}"))?;
        fs::write(&path, data).map_err(|e| format!("Không thể lưu cấu hình: {e}"))
    }
}
