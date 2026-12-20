use regex::Regex;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;
use tauri::menu::{Menu, MenuItem, Submenu};
use tauri::{AppHandle, Manager, State, Theme, WebviewUrl, WebviewWindowBuilder};

const SITE: &str = "https://gacha.chi.qzz.io";

/// 主題模式（system/light/dark）：Rust 端是唯一來源，
/// 存 app config 目錄的 theme-mode.txt，同步視窗標題列與網站 chi-theme-mode。
struct ThemeState(Mutex<String>);

fn normalize_mode(mode: &str) -> &'static str {
    match mode {
        "light" => "light",
        "dark" => "dark",
        _ => "system",
    }
}

fn theme_file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("theme-mode.txt"))
}

fn load_theme_mode(app: &AppHandle) -> String {
    theme_file(app)
        .and_then(|f| fs::read_to_string(f).ok())
        .map(|s| normalize_mode(s.trim()).to_string())
        .unwrap_or_else(|| "system".to_string())
}

/// 模式對應的視窗主題；system 交給作業系統。
fn window_theme(mode: &str) -> Option<Theme> {
    match mode {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    }
}

/// 把模式寫進網站 localStorage 並即時套用（不重載）。
fn apply_theme_script(mode: &str) -> String {
    format!(
        r#"(function() {{
  try {{ localStorage.setItem('chi-theme-mode', '{mode}'); }} catch (e) {{}}
  var eff = '{mode}' === 'system'
    ? (window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light')
    : '{mode}';
  document.documentElement.setAttribute('data-chi-theme', eff);
  document.documentElement.setAttribute('data-theme', eff);
  document.querySelectorAll('.theme-row button').forEach(function(b) {{
    b.setAttribute('aria-pressed', String(b.dataset.mode === '{mode}'));
  }});
  var btn = document.querySelector('#themeBtn');
  if (btn) btn.textContent = {{ system: '跟隨系統', light: '淺色', dark: '深色' }}['{mode}'];
  window.dispatchEvent(new CustomEvent('chi-theme-mode-change', {{ detail: '{mode}' }}));
}})();"#
    )
}

/// 設定模式：持久化＋視窗主題＋目前頁面即時套用（網站頁與本機頁都吃這支注入，
/// 本機頁另有自己的 data-theme 切換，見 index.html）。
fn set_theme(app: &AppHandle, mode: &str) {
    let mode = normalize_mode(mode);
    if let Some(state) = app.try_state::<ThemeState>() {
        *state.0.lock().unwrap() = mode.to_string();
    }
    if let Some(file) = theme_file(app) {
        if let Some(dir) = file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(&file, mode);
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_theme(window_theme(mode));
        let _ = win.eval(&apply_theme_script(mode));
    }
}

#[tauri::command]
fn get_theme_mode(state: State<'_, ThemeState>) -> String {
    state.0.lock().unwrap().clone()
}

#[tauri::command]
fn set_theme_mode(app: AppHandle, mode: String) {
    set_theme(&app, &mode);
}

/// 待匯入連結：只放記憶體，注入後清除，不寫 log、不落地。
#[derive(Default)]
struct PendingImport(Mutex<Option<(String, String)>>); // (game, url)

#[derive(Serialize, Clone)]
struct FoundLink {
    game: String,  // hk4e / hkrpg / nap / ww（對應網站 <game>-import.html）
    label: String, // 顯示名
    url: String,   // 含 authkey，只在記憶體與 IPC 之間傳遞
    source_mtime: u64,
}

fn label_of(game: &str) -> &'static str {
    match game {
        "hk4e" => "原神",
        "hkrpg" => "崩壞：星穹鐵道",
        "nap" => "絕區零",
        "ww" => "鳴潮",
        _ => "未知遊戲",
    }
}

/// 共享讀取：遊戲執行中快取檔被鎖時仍可讀（Windows share_mode 全開）。
fn read_shared(path: &Path) -> Option<Vec<u8>> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
        opts.share_mode(0x0000_0001 | 0x0000_0002 | 0x0000_0004);
    }
    let mut f = opts.open(path).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn mtime_secs(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 米哈遊連結：getGachaLog / getLdGachaLog 或 webview 頁，必須帶 authkey。
/// 快取是 binary，URL 以 ASCII 明文夾在其中，用 lossy 轉字串後撈。
fn hoyo_urls(text: &str) -> Vec<String> {
    let re = Regex::new(
        r#"https://[^\s\x00"'<>\\]+?(?:getLdGachaLog|getGachaLog|index\.html)[^\s\x00"'<>\\]*"#,
    )
    .expect("static regex");
    re.find_iter(text)
        .map(|m| m.as_str().trim_end_matches(['.', ',', ';']).to_string())
        .filter(|u| u.contains("authkey="))
        .collect()
}

/// 鳴潮連結：aki-gm-resources(-oversea) 的 convene record 頁。
fn wuwa_urls(text: &str) -> Vec<String> {
    let re = Regex::new(
        r#"https://aki-gm-resources(?:-oversea)?\.aki-game\.(?:net|com)/aki/gacha/index\.html#/record[^\s\x00"'<>\\]*"#,
    )
    .expect("static regex");
    re.find_iter(text).map(|m| m.as_str().to_string()).collect()
}

/// 依 game_biz 判斷遊戲；沒有就看 URL 路徑/host 裡的代號。
fn detect_game(url: &str) -> Option<&'static str> {
    if url.contains("aki-gm-resources") {
        return Some("ww");
    }
    for (needle, game) in [
        ("game_biz=hk4e", "hk4e"),
        ("game_biz=hkrpg", "hkrpg"),
        ("game_biz=nap", "nap"),
        ("public-operation-hk4e", "hk4e"),
        ("public-operation-hkrpg", "hkrpg"),
        ("public-operation-nap", "nap"),
        ("/hk4e/", "hk4e"),
        ("/hkrpg/", "hkrpg"),
        ("/nap/", "nap"),
    ] {
        if url.contains(needle) {
            return Some(game);
        }
    }
    None
}

/// 從 Unity log（Player.log / output_log.txt）推遊戲 Data 目錄。
/// log 開頭會寫安裝路徑，找第一個以 *_Data 結尾的 Windows 絕對路徑。
fn data_dir_from_log(log: &Path) -> Option<PathBuf> {
    let bytes = read_shared(log)?;
    // 只看開頭 256KB，安裝路徑在 bootstrap 區
    let head = &bytes[..bytes.len().min(256 * 1024)];
    let text = String::from_utf8_lossy(head);
    let re = Regex::new(r#"[A-Za-z]:[\\/][^\r\n"'<>]*?_Data"#).expect("static regex");
    re.find(&text).map(|m| PathBuf::from(m.as_str().replace('/', "\\")))
}

/// webCaches 底下所有 Cache_Data\data_2 / data_1（含版本子目錄與無版本兩種版式）。
fn cache_files(web_caches: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut bases = vec![web_caches.to_path_buf()];
    if let Ok(entries) = fs::read_dir(web_caches) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                bases.push(e.path());
            }
        }
    }
    for base in bases {
        for name in ["data_2", "data_1"] {
            let p = base.join("Cache").join("Cache_Data").join(name);
            if p.is_file() {
                out.push(p);
            }
        }
    }
    out
}

fn user_profile() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

/// 米哈遊三款：LocalLow log 位置（國際服）＋陸服原神目錄名備援。
fn hoyo_log_paths() -> Vec<PathBuf> {
    let Some(home) = user_profile() else {
        return Vec::new();
    };
    let low = home.join("AppData").join("LocalLow");
    vec![
        low.join("miHoYo").join("Genshin Impact").join("output_log.txt"),
        low.join("miHoYo").join("原神").join("output_log.txt"),
        low.join("Cognosphere").join("Star Rail").join("Player.log"),
        low.join("Cognosphere").join("Star Rail").join("Player-prev.log"),
        low.join("miHoYo").join("崩坏：星穹铁道").join("Player.log"),
        low.join("miHoYo").join("ZenlessZoneZero").join("Player.log"),
        low.join("miHoYo").join("ZenlessZoneZero").join("Player-prev.log"),
    ]
}

/// 鳴潮常見安裝根目錄（各磁碟掃常見相對路徑；註冊表查詢未做，見 README）。
fn wuwa_roots() -> Vec<PathBuf> {
    let rels = [
        "Wuthering Waves Game",
        "Wuthering Waves\\Wuthering Waves Game",
        "Program Files\\Wuthering Waves\\Wuthering Waves Game",
        "SteamLibrary\\steamapps\\common\\Wuthering Waves",
        "SteamLibrary\\steamapps\\common\\Wuthering Waves\\Wuthering Waves Game",
        "Program Files (x86)\\Steam\\steamapps\\common\\Wuthering Waves\\Wuthering Waves Game",
        "Program Files\\Epic Games\\WutheringWavesj3oFh\\Wuthering Waves Game",
    ];
    let mut out = Vec::new();
    for drive in ['C', 'D', 'E', 'F'] {
        for rel in rels {
            out.push(PathBuf::from(format!("{drive}:\\{rel}")));
        }
    }
    out
}

fn collect_from_file(
    path: &Path,
    wuwa: bool,
    best: &mut HashMap<String, FoundLink>,
) {
    let Some(bytes) = read_shared(path) else {
        return;
    };
    let text = String::from_utf8_lossy(&bytes);
    let urls = if wuwa { wuwa_urls(&text) } else { hoyo_urls(&text) };
    let mt = mtime_secs(path);
    // 檔案內越後面越新；同遊戲取「檔案 mtime 最新、且位置最後」的一條
    for url in urls {
        let Some(game) = detect_game(&url) else {
            continue;
        };
        let replace = match best.get(game) {
            None => true,
            Some(prev) => mt >= prev.source_mtime,
        };
        if replace {
            best.insert(
                game.to_string(),
                FoundLink {
                    game: game.to_string(),
                    label: label_of(game).to_string(),
                    url,
                    source_mtime: mt,
                },
            );
        }
    }
}

/// 掃本機快取，回傳每款遊戲最新一條連結（authkey 只在記憶體傳遞）。
#[tauri::command]
fn scan_links() -> Vec<FoundLink> {
    let mut best: HashMap<String, FoundLink> = HashMap::new();

    // 米哈遊：log 推 Data 目錄 → webCaches；另掃 LocalLow 底下直接放 webCaches 的版式
    let mut web_caches_dirs: Vec<PathBuf> = Vec::new();
    for log in hoyo_log_paths() {
        if let Some(data) = data_dir_from_log(&log) {
            web_caches_dirs.push(data.join("webCaches"));
        }
        if let Some(parent) = log.parent() {
            web_caches_dirs.push(parent.join("webCaches"));
        }
    }
    web_caches_dirs.sort();
    web_caches_dirs.dedup();
    for dir in &web_caches_dirs {
        for file in cache_files(dir) {
            collect_from_file(&file, false, &mut best);
        }
    }

    // 鳴潮：Client.log（新版可能編碼，撈不到時靠 debug.log 明文備援）
    for root in wuwa_roots() {
        let client_log = root.join("Client").join("Saved").join("Logs").join("Client.log");
        if client_log.is_file() {
            collect_from_file(&client_log, true, &mut best);
        }
        let debug_log = root
            .join("Client")
            .join("Binaries")
            .join("Win64")
            .join("ThirdParty")
            .join("KrPcSdk_Global")
            .join("KRSDKRes")
            .join("KRSDKWebView")
            .join("debug.log");
        if debug_log.is_file() {
            collect_from_file(&debug_log, true, &mut best);
        }
    }

    let mut out: Vec<FoundLink> = best.into_values().collect();
    out.sort_by(|a, b| b.source_mtime.cmp(&a.source_mtime));
    out
}

/// 前端選好連結後呼叫：暫存待匯入連結，前端再導向匯入頁，
/// on_page_load 看到匯入頁載入完成就注入填表 JS。
#[tauri::command]
fn set_pending_import(state: State<'_, PendingImport>, game: String, url: String) {
    *state.0.lock().unwrap() = Some((game, url));
}

fn fill_script(url: &str) -> String {
    // url 以 JSON 字串嵌入，避免跳脫問題
    let url_json = serde_json::to_string(url).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"(function() {{
  var link = {url_json};
  var tries = 0;
  var timer = setInterval(function() {{
    tries++;
    var card = document.getElementById('dataCard');
    var input = document.getElementById('linkInput');
    var btn = document.getElementById('fetchBtn');
    var ready = card && card.textContent.indexOf('載入中') === -1;
    if (input && (ready || tries >= 150)) {{
      clearInterval(timer);
      input.value = link;
      input.dispatchEvent(new Event('input', {{ bubbles: true }}));
      input.dispatchEvent(new Event('change', {{ bubbles: true }}));
      if (ready && btn) btn.click();
    }} else if (tries >= 150) {{
      clearInterval(timer);
    }}
  }}, 100);
}})();"#
    )
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(PendingImport::default())
        .invoke_handler(tauri::generate_handler![
            scan_links,
            set_pending_import,
            get_theme_mode,
            set_theme_mode
        ])
        .setup(|app| {
            // 主題模式先載入，視窗建立時就套對的標題列顏色
            let initial_mode = load_theme_mode(app.handle());
            app.manage(ThemeState(Mutex::new(initial_mode.clone())));

            // 原生選單：導航到網站後本機工具列不在，靠選單回首頁／抓連結／切主題
            let home = MenuItem::with_id(app, "home", "紀錄首頁", true, None::<&str>)?;
            let scan = MenuItem::with_id(app, "scan", "抓連結匯入", true, None::<&str>)?;
            let theme_system =
                MenuItem::with_id(app, "theme_system", "跟隨系統", true, None::<&str>)?;
            let theme_light =
                MenuItem::with_id(app, "theme_light", "淺色", true, None::<&str>)?;
            let theme_dark =
                MenuItem::with_id(app, "theme_dark", "深色", true, None::<&str>)?;
            let theme_menu = Submenu::with_items(
                app,
                "主題",
                true,
                &[&theme_system, &theme_light, &theme_dark],
            )?;
            let menu = Menu::with_items(app, &[&home, &scan, &theme_menu])?;
            app.set_menu(menu)?;
            app.on_menu_event(|app, event| {
                match event.id().as_ref() {
                    "theme_system" => set_theme(app, "system"),
                    "theme_light" => set_theme(app, "light"),
                    "theme_dark" => set_theme(app, "dark"),
                    id => {
                        if let Some(win) = app.get_webview_window("main") {
                            match id {
                                "home" => {
                                    let _ = win.eval(&format!("location.href = '{SITE}/';"));
                                }
                                "scan" => {
                                    // 回本機頁並自動掃描（index.html 看 ?scan=1）
                                    let _ = win.eval("location.href = 'index.html?scan=1';");
                                }
                                _ => {}
                            }
                        }
                    }
                }
            });

            let win = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("ChiGacha")
                .inner_size(1180.0, 820.0)
                .min_inner_size(860.0, 600.0)
                .theme(window_theme(&initial_mode))
                .on_page_load(|win, payload| {
                    if payload.event() != tauri::webview::PageLoadEvent::Finished {
                        return;
                    }
                    let url = payload.url().to_string();
                    // 網站頁載入完成：把 App 模式同步進網站 chi-theme-mode。
                    // 遠端頁面無法回呼 Rust，所以網站內切換主題只在該頁有效，
                    // 下次載入以 App 模式為準（切換請用選單或本機首頁）。
                    if url.starts_with(SITE) {
                        if let Some(state) = win.try_state::<ThemeState>() {
                            let mode = state.0.lock().unwrap().clone();
                            let _ = win.eval(&apply_theme_script(&mode));
                        }
                    }
                    if !url.contains("-import.html") {
                        return;
                    }
                    let state = win.state::<PendingImport>();
                    let pending = state.0.lock().unwrap().take();
                    if let Some((_game, link)) = pending {
                        let _ = win.eval(&fill_script(&link));
                    }
                })
                .build()?;
            let _ = win;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
