// ============================================================================
// 磁盘清理工具 - 主入口
// Windows专属的智能磁盘清理工具
// ============================================================================

// 模块声明
mod cleaner;
mod commands;
mod data_dir;
mod disk_health;
mod logger;
mod logging;
mod mover;
mod runtime;
mod scanner;
mod system_info;

// 导出命令模块
use commands::*;

// ============================================================================
/// 把主窗口收进当前显示器工作区。
///
/// 配置里的 1340x750 是按 1080p 屏幕定的，但 1366x768 的笔记本只留得住 728 高，
/// 窗口会顶到任务栏下面、底部动作条永远看不见。这里只做「收」不做「放」：
/// 放得下就原样不动，放不下才按工作区 94% 缩一次并重新居中。
/// 之所以不无条件设置尺寸，是因为用户自己拖过窗口之后，配置值已经不代表实际尺寸了。
fn fit_main_window_to_work_area(app: &tauri::App) {
    use tauri::Manager;

    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let Ok(Some(monitor)) = window.current_monitor() else {
        return;
    };

    let scale = monitor.scale_factor();
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }

    // 工作区是物理像素，换算回逻辑像素才和配置里的 width/height 同单位。
    let area = monitor.work_area();
    let max_width = (area.size.width as f64 / scale * 0.94).floor();
    let max_height = (area.size.height as f64 / scale * 0.94).floor();

    let Ok(size) = window.inner_size() else {
        return;
    };
    let current_width = size.width as f64 / scale;
    let current_height = size.height as f64 / scale;

    if current_width <= max_width && current_height <= max_height {
        return;
    }

    // 下限跟 tauri.conf.json 的 minWidth/minHeight 对齐，否则会被窗口管理器再纠正一次。
    let width = current_width.min(max_width).max(880.0);
    let height = current_height.min(max_height).max(560.0);
    let _ = window.set_size(tauri::LogicalSize::new(width, height));
    let _ = window.center();
}

// ============================================================================
/// 应用程序入口点
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 初始化日志：stderr + 数据目录 logs/app.log
    // 【为什么不用 env_logger::init()】打包后是 windows 子系统、没有控制台，
    // stderr 无处可去，日志会全部丢失，真机上出问题什么都看不到。
    logging::init_logging();

    // 单实例协作必须放在建窗之前。
    //
    // 同一份 WebView2 用户数据目录只允许一个浏览器进程组：第二个进程的窗口会被系统
    // 搬到屏幕外压成一条，用户看到的就是「打不开界面」。提权重启正好撞上这条 ——
    // 管理员实例开始建窗时旧实例还没退干净。
    //
    // 所以分两种情况：
    //  · 带提权标记启动：等旧实例让位（最多 3 秒），等不到也继续建窗（有窗口总比不启动好）。
    //  · 普通重复启动：把已经开着的窗口拿到前台，自己直接退出，不建第二个窗口。
    if std::env::args().any(|argument| argument == runtime::ELEVATED_RELAUNCH_FLAG) {
        let still_running = runtime::wait_for_other_instances(std::time::Duration::from_secs(3));
        if still_running > 0 {
            log::warn!("提权重启后仍有 {still_running} 个旧实例未退出，继续创建窗口");
        }
    } else {
        let other_instances = runtime::other_instance_process_ids();
        if !other_instances.is_empty() {
            runtime::focus_existing_instance(&other_instances);
            return;
        }
    }

    // 便携版必须在 Tauri 自动创建窗口前指定 WebView2 绝对数据目录，
    // 否则 localStorage 会继续落到 AppData，便携包移动后设置不会跟随。
    let portable_webview_data_directory = runtime::prepare_portable_webview_data_directory();
    // 开发环境把实际生效的存储路径打到日志，便于区分"数据去了哪"是模式判定还是自定义目录导致。
    #[cfg(debug_assertions)]
    data_dir::log_storage_diagnostics();
    let mut context = tauri::generate_context!();
    if portable_webview_data_directory.is_some() {
        for window_config in &mut context.config_mut().app.windows {
            window_config.create = false;
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .setup(move |app| {
            if let Some(webview_data_directory) = portable_webview_data_directory.clone() {
                let window_configs = app.config().app.windows.clone();
                for window_config in window_configs {
                    tauri::WebviewWindowBuilder::from_config(app.handle(), &window_config)?
                        .data_directory(webview_data_directory.join(&window_config.label))
                        .build()?;
                }
            }
            fit_main_window_to_work_area(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // 磁盘信息
            get_disk_info,
            get_local_drives,
            get_disk_health,
            // 扫描相关
            scan_junk_files,
            scan_deep_junk_files,
            cancel_deep_junk_scan,
            get_deep_junk_category_page,
            scan_large_files,
            cancel_large_file_scan,
            scan_disk_units,
            cancel_disk_unit_scan,
            move_disk_units,
            cancel_disk_unit_move,
            restore_moved_unit,
            list_installed_programs,
            scan_social_cache,
            // 删除相关
            delete_files,
            // 工具函数
            open_disk_cleanup,
            open_in_folder,
            open_file,
            open_recycle_bin,
            // 系统瘦身
            check_admin_privilege,
            relaunch_as_admin,
            // 旧驱动清理
            // 卸载残留和注册表清理
            scan_uninstall_leftovers,
            delete_leftover_folders,
            // 增强删除
            enhanced_delete_files,
            delete_deep_junk_files,
            // 永久删除（深度清理）
            delete_leftovers_permanent,
            // 回收区（删错能捡回来，清空才真正腾出空间）
            list_trash_items,
            get_trash_usage,
            restore_trash_items,
            purge_trash_items,
            purge_all_trash,
            // 系统信息
            get_system_info,
            get_distribution_channel,
            // 清理日志
            record_cleanup_action,
            open_logs_folder,
            // C盘热点扫描
            // 右键菜单清理
            // 系统快捷工具
            // C 盘全盘变化分析
            // 数据目录管理
            get_storage_location_info,
            get_storage_write_diagnostic,
            migrate_legacy_portable_data,
            set_data_directory,
            list_clearable_data_items,
            clear_selected_local_data,
            pick_folder_dialog,
            // 文件搬家（搬走个人文件 / 程序缓存，原位置留联接保证程序照旧能用）
            scan_movable_files,
            cancel_movable_scan,
            move_files,
            cancel_move_files,
            list_protected_roots,
            list_movable_caches,
            move_cache_dirs,
            list_moved_items,
            restore_cache_dir,
            restore_all_moved,
            list_moved_files,
            restore_moved_file,
            list_app_data_dirs,
            move_app_data_dirs,
            restore_app_data_dir,
        ])
        .run(context)
        .expect("启动应用程序时发生错误");
}
