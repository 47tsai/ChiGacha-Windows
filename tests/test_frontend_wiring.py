#!/usr/bin/env python3
"""前端接線守門：v0.1.2 所有按鈕沒作用的根因是本機頁第一行
`window.__TAURI__.core.invoke`，而 Tauri v2 預設不注入 __TAURI__
（withGlobalTauri 預設 false），整支 script 直接死掉、按鈕全沒綁上。
這裡守住三件事，任一被拿掉就紅：
1. tauri.conf.json 開 withGlobalTauri。
2. index.html 取 invoke 有防呆與 __TAURI_INTERNALS__ 備援，不裸取。
3. 原生選單切主題的注入（lib.rs apply_theme_script）同時更新本機頁
   data-theme／按鈕狀態並派 chi-theme-mode-change 事件。
"""
import json
import pathlib

ROOT = pathlib.Path(__file__).resolve().parent.parent


def main():
    conf = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    assert conf["app"].get("withGlobalTauri") is True, "withGlobalTauri 必須開，否則 __TAURI__ 不存在"

    html = (ROOT / "src/index.html").read_text(encoding="utf-8")
    assert "const invoke = window.__TAURI__.core.invoke;" not in html, "invoke 不可裸取，__TAURI__ 不存在時整支 script 會死"
    assert "__TAURI_INTERNALS__" in html, "invoke 要有 __TAURI_INTERNALS__ 備援"
    assert "chi-theme-mode-change" in html, "本機頁要聽選單切主題事件"

    lib = (ROOT / "src-tauri/src/lib.rs").read_text(encoding="utf-8")
    assert "data-theme" in lib, "選單注入要更新本機頁 data-theme"
    assert "chi-theme-mode-change" in lib, "選單注入要派 chi-theme-mode-change 事件"

    # 版號三處一致，避免 release 檔名與程式版號對不上
    cargo = (ROOT / "src-tauri/Cargo.toml").read_text(encoding="utf-8")
    assert f'version = "{conf["version"]}"' in cargo, "Cargo.toml 版號要跟 tauri.conf.json 一致"

    print("PASS: withGlobalTauri 開、invoke 有備援、選單主題注入完整、版號一致", conf["version"])


if __name__ == "__main__":
    main()
