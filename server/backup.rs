use std::fs;
use std::path::Path;

use crate::app::AppState;
use crate::db::{GuardDatabase, now_ms};
use crate::models::BackupInfo;

pub fn list_backups(dir: &str) -> Vec<BackupInfo> {
    let mut items = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return items;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("guard-") || !name.ends_with(".db") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let created_at = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        items.push(BackupInfo {
            file: name.to_string(),
            size_bytes: meta.len(),
            created_at,
        });
    }
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    items
}

pub fn run_backup(db: &GuardDatabase, dir: &str, keep: u32) -> Result<BackupInfo, String> {
    fs::create_dir_all(dir).map_err(|e| format!("create backup dir: {e}"))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let file = format!("guard-{stamp}.db");
    let path = Path::new(dir).join(&file);
    db.backup_to(&path.to_string_lossy()).map_err(|e| e.to_string())?;
    let meta = fs::metadata(&path).map_err(|e| e.to_string())?;
    let created_at = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(now_ms);

    // Prune old backups beyond retention count.
    let existing = list_backups(dir);
    let keep_n = keep.max(1) as usize;
    for old in existing.into_iter().skip(keep_n) {
        let _ = fs::remove_file(Path::new(dir).join(&old.file));
    }

    Ok(BackupInfo {
        file,
        size_bytes: meta.len(),
        created_at,
    })
}

pub fn maybe_run_scheduled_backup(state: &AppState) {
    let settings = state.get_settings();
    if !settings.backup_enabled {
        return;
    }
    let backups = list_backups(&state.config.backup_dir);
    let interval_ms = settings.backup_interval_hours.max(1) as i64 * 3_600_000;
    if let Some(latest) = backups.first()
        && now_ms() - latest.created_at < interval_ms
    {
        return;
    }
    if let Err(err) = run_backup(&state.db, &state.config.backup_dir, settings.backup_keep) {
        eprintln!("[subconverter-guard] scheduled backup failed: {err}");
    }
}
