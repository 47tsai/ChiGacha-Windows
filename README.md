# ChiGacha Windows 版

Tauri v2 殼，開 [gacha.chi.qzz.io](https://gacha.chi.qzz.io) 看抽卡紀錄，
外加「抓連結匯入」：從 PC 遊戲本機快取撈抽卡紀錄連結，判斷遊戲後
自動導到網站匯入頁（`<game>-import.html`）填入連結並觸發讀取。
authkey 只在記憶體傳遞，不寫 log、不落地。

## 用法

1. 先在遊戲裡打開抽卡紀錄頁，等它載入完（連結這時才會寫進本機快取）。
2. 開 ChiGacha，點「抓連結匯入」，選遊戲。
3. 自動跳匯入頁、填連結、開始讀取；之後照網站流程同步即可。

視窗上方選單有「紀錄首頁」與「抓連結匯入」，在網站頁面裡也能切回來。

## 抓連結原理

米哈遊三款（原神／崩鐵／絕區零）：

- 讀 Unity log 推遊戲安裝的 Data 目錄：
  - 原神 `%USERPROFILE%\AppData\LocalLow\miHoYo\Genshin Impact\output_log.txt`（陸服目錄名「原神」備援）
  - 崩鐵 `%USERPROFILE%\AppData\LocalLow\Cognosphere\Star Rail\Player.log`（含 Player-prev.log）
  - 絕區零 `%USERPROFILE%\AppData\LocalLow\miHoYo\ZenlessZoneZero\Player.log`
- 掃 `<Data>\webCaches\<版本>\Cache\Cache_Data\data_2`（含 data_1、無版本子目錄版式，
  及 LocalLow 底下直接放 webCaches 的版式），以 Windows 共享讀取開啟，
  遊戲執行中檔案被鎖也讀得到。
- regex 撈含 `authkey=` 的 `getGachaLog`／`getLdGachaLog`／webview `index.html` 連結，
  依 `game_biz`（hk4e／hkrpg／nap）判斷遊戲，每款取最新一條。

鳴潮：

- 掃常見安裝路徑（C–F 磁碟的官方啟動器／Steam／Epic 常見目錄）底下的
  `Client\Saved\Logs\Client.log` 與
  `Client\Binaries\Win64\ThirdParty\KrPcSdk_Global\KRSDKRes\KRSDKWebView\debug.log`，
  撈 `aki-gm-resources(-oversea)` 的 convene record 連結。

## 打包

GitHub Actions（`.github/workflows/build.yml`）：windows-latest + Rust stable +
tauri-action，產 NSIS 安裝檔上傳 artifact；推 `v*` tag 或手動勾 release 時
另外建 GitHub Release（prerelease）。安裝檔未簽名，SmartScreen 會跳警告，
選「仍要執行」即可。

## 未驗證事項（PC 實測待齊有電腦時，筆電 2027 年才回來）

- Rust 程式碼未在本地編譯（開發機無 Rust 工具鏈），第一次 CI 可能要修小錯：
  特別是 `on_page_load`、選單 API 與 capabilities 設定。
- 各遊戲路徑依公開社群工具的作法查證（2026-12-18），未在實機驗證；
  遊戲改版可能換快取版式（例如 webCaches 版本子目錄增減，已用遞迴掃描涵蓋）。
- 鳴潮新版 Client.log 可能編碼而非明文，撈不到時靠 debug.log 備援；
  若兩者都撈不到，需再研究解碼或改讀其他來源。
- 鳴潮安裝路徑只掃常見目錄，沒做註冊表查詢；裝在自訂路徑會找不到。
- authkey 有效期約一天（鳴潮 record 連結更短），抓到要盡快匯入；
  過期就回遊戲重開紀錄頁再抓一次。
- 網站同步金鑰存在 WebView 的 localStorage，跟瀏覽器不互通，App 內要重填一次。
