#!/usr/bin/env python3
"""重現 lib.rs 的 regex 撈連結邏輯，用假快取 binary 驗證（authkey 全為假值）。

Rust 端 pattern（lib.rs hoyo_urls / wuwa_urls / detect_game）逐字對應：
  hoyo: https://[^\\s\\x00"'<>\\\\]+?(?:getLdGachaLog|getGachaLog|index\\.html)[^\\s\\x00"'<>\\\\]*
        再 filter 含 authkey=
  wuwa: https://aki-gm-resources(?:-oversea)?\\.aki-game\\.(?:net|com)/aki/gacha/index\\.html#/record[^\\s\\x00"'<>\\\\]*
"""
import pathlib
import re
import struct

HOYO_RE = re.compile(r"""https://[^\s\x00"'<>\\]+?(?:getLdGachaLog|getGachaLog|index\.html)[^\s\x00"'<>\\]*""")
WUWA_RE = re.compile(r"""https://aki-gm-resources(?:-oversea)?\.aki-game\.(?:net|com)/aki/gacha/index\.html#/record[^\s\x00"'<>\\]*""")

def hoyo_urls(text):
    return [u.rstrip(".,;") for u in HOYO_RE.findall(text) if "authkey=" in u]

def wuwa_urls(text):
    return WUWA_RE.findall(text)

def detect_game(url):
    if "aki-gm-resources" in url:
        return "ww"
    for needle, game in [
        ("game_biz=hk4e", "hk4e"), ("game_biz=hkrpg", "hkrpg"), ("game_biz=nap", "nap"),
        ("public-operation-hk4e", "hk4e"), ("public-operation-hkrpg", "hkrpg"),
        ("public-operation-nap", "nap"),
        ("/hk4e/", "hk4e"), ("/hkrpg/", "hkrpg"), ("/nap/", "nap"),
    ]:
        if needle in url:
            return game
    return None

def fake_cache(*urls):
    """造一份假 data_2：binary 雜訊 + 1/0/ 分隔 + URL + NUL。"""
    blob = b"\x00\x01\x02CACHE\xff\xfe" + struct.pack("<I", 12345)
    for u in urls:
        blob += b"1/0/" + u.encode() + b"\x00\x00\x9f\x80junk"
    return blob

def main():
    hsr_old = ("https://public-operation-hkrpg-sg.hoyoverse.com/common/gacha_record/api/"
               "getGachaLog?authkey_ver=1&sign_type=2&auth_appid=webview_gacha"
               "&authkey=FAKE_OLD_KEY&game_biz=hkrpg_global&lang=zh-tw")
    hsr_new = hsr_old.replace("FAKE_OLD_KEY", "FAKE_NEW_KEY")
    genshin = ("https://public-operation-hk4e-sg.hoyoverse.com/gacha_info/api/"
               "getGachaLog?authkey=FAKE_GI_KEY&game_biz=hk4e_global")
    zzz = ("https://public-operation-nap-sg.hoyoverse.com/common/gacha_record/api/"
           "getGachaLog?authkey=FAKE_ZZZ_KEY&game_biz=nap_global")
    no_key = "https://public-operation-hkrpg-sg.hoyoverse.com/common/gacha_record/api/getGachaLog?game_biz=hkrpg_global"
    webview = ("https://gs.hoyoverse.com/hkrpg/event/e20211215gacha-v2/index.html"
               "?authkey=FAKE_WEB_KEY&game_biz=hkrpg_global")
    wuwa = ("https://aki-gm-resources-oversea.aki-game.net/aki/gacha/index.html#/record"
            "?player_id=100000001&record_id=FAKE_RECORD&svr_id=FAKE_SVR&gacha_type=1&lang=zh-Hant")

    cache = fake_cache(hsr_old, no_key, genshin, zzz, webview, hsr_new)
    text = cache.decode("utf-8", errors="replace")
    urls = hoyo_urls(text)
    assert no_key not in urls, "沒 authkey 的不該撈"
    assert urls[-1] == hsr_new, f"最後一條應為最新崩鐵連結，拿到 {urls[-1]}"
    games = {detect_game(u) for u in urls}
    assert games == {"hkrpg", "hk4e", "nap"}, games

    # 同遊戲取最後一條（lib.rs collect_from_file 的順序語意）
    best = {}
    for u in urls:
        best[detect_game(u)] = u
    assert best["hkrpg"] == hsr_new
    assert best["hk4e"] == genshin and best["nap"] == zzz

    log = ("[2026.12.18-12.00.00:000][  0]LogWebView: OpenURL " + wuwa + " \"\n").encode()
    wurls = wuwa_urls(log.decode())
    assert wurls == [wuwa], wurls
    assert detect_game(wurls[0]) == "ww"

    # Data 目錄推導 regex（lib.rs data_dir_from_log）
    log_head = "Loading player data from D:/Games/Star Rail/StarRail_Data/data.unity3d\n"
    m = re.search(r"[A-Za-z]:[\\/][^\r\n\"'<>]*?_Data", log_head)
    assert m and m.group(0) == "D:/Games/Star Rail/StarRail_Data", m

    print("PASS: hoyo 撈到", len(urls), "條（已濾掉無 authkey），遊戲判斷", sorted(games))
    print("PASS: 鳴潮連結、Data 目錄推導皆正確")


def check_frontend_wiring():
    """v0.1.2 所有按鈕沒作用：withGlobalTauri 未開、invoke 裸取讓 script 死掉。
    CI 只跑這支，所以接線守門併在這裡（tests/test_frontend_wiring.py 同內容）。"""
    import json
    root = pathlib.Path(__file__).resolve().parent.parent
    conf = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    assert conf["app"].get("withGlobalTauri") is True
    html = (root / "src/index.html").read_text(encoding="utf-8")
    assert "const invoke = window.__TAURI__.core.invoke;" not in html
    assert "__TAURI_INTERNALS__" in html and "chi-theme-mode-change" in html
    lib = (root / "src-tauri/src/lib.rs").read_text(encoding="utf-8")
    assert "data-theme" in lib and "chi-theme-mode-change" in lib
    print("PASS: 前端接線（withGlobalTauri／invoke 備援／選單主題注入）")

if __name__ == "__main__":
    main()
    check_frontend_wiring()
