#!/usr/bin/env python3
"""Validate the built HAP, including the native Rust/N-API link boundary."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
from zipfile import ZipFile


def require(ok, detail):
    if not ok:
        raise SystemExit(f"invalid HarmonyOS PC package: {detail}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("hap", type=Path)
    args = parser.parse_args()
    ndk = os.environ.get("OHOS_NDK_HOME", "/Applications/DevEco-Studio.app/Contents/sdk/default/openharmony/native")
    readelf = Path(ndk) / "llvm/bin/llvm-readelf"
    if not readelf.exists():
        readelf = shutil.which("llvm-readelf") or shutil.which("readelf")
    require(readelf, "set OHOS_NDK_HOME or install llvm-readelf")
    with ZipFile(args.hap) as z, tempfile.TemporaryDirectory() as tmp:
        require(z.testzip() is None, "archive CRC")
        manifest = json.loads(z.read("module.json"))
        module = manifest["module"]
        require(module["deviceTypes"] == ["2in1"], "PC/2in1 target missing")
        ability = next(a for a in module["abilities"] if a["name"] == module["mainElement"])
        require(set(ability["supportWindowMode"]) == {"fullscreen", "floating", "split"}, "window modes")
        require(any(a.get("type") == "statusBarView" and a["name"] == "JianTrayAbility"
                    for a in module.get("extensionAbilities", [])), "tray extension")
        require(ability.get("launchType") == "singleton", "quick actions must reuse the main window")
        code = z.read("ets/modules.abc")
        for symbol in ("NodeContent", "ContentSlot", "WebviewController", "webViews", "loadData",
                       "pages/TrayPanel", "addToStatusBar", "removeFromStatusBar", "addQuickTask",
                       "getTasksFromCategory", "updateQuickTask", "deleteQuickTask"):
            require(symbol.encode() in code, f"missing ArkTS binding {symbol}")
        require(b"XComponent" not in code, "unexpected XComponent dependency")
        require(not any(n.endswith((".wasm", ".html")) for n in z.namelist()), "unexpected web payload")
        abi = "arm64-v8a"
        libs = {}
        for name in ("libjian_host_ohos.so", "libjian_pc.so"):
            data = z.read(f"libs/{abi}/{name}")
            require(data[:6] == b"\x7fELF\x02\x01" and struct.unpack_from("<HH", data, 16) == (3, 183), name)
            so = Path(tmp) / name
            so.write_bytes(data)
            libs[name] = subprocess.check_output([str(readelf), "-W", "--dyn-syms", "-d", str(so)], text=True)
        host, bridge = libs["libjian_host_ohos.so"], libs["libjian_pc.so"]
        for symbol in ("jian_pc_open_canvas", "jian_pc_event", "jian_pc_draw", "jian_pc_web_views", "jian_pc_close"):
            require(any(line.split()[-1:] == [symbol] and "UND" not in line for line in host.splitlines()), symbol)
            require(any(line.split()[-1:] == [symbol] and "UND" in line for line in bridge.splitlines()), symbol)
        require("XComponent" not in bridge and "OH_NativeWindow_CreateNativeWindowFromSurfaceId" not in bridge,
                "unexpected surface bridge")
        for symbol in ("libjian_host_ohos.so", "libace_ndk.z.so", "libnative_drawing.so", "libace_napi.z.so",
                       "OH_ArkUI_NodeContent_AddNode", "OH_ArkUI_NodeContent_RemoveNode", "OH_ArkUI_DrawContext_GetCanvas",
                       "OH_Drawing_CanvasDrawBitmap", "OH_Drawing_BitmapGetPixels", "napi_module_register"):
            require(symbol in bridge, symbol)
        print(json.dumps({"bundle": manifest["app"]["bundleName"], "devices": module["deviceTypes"],
                          "native_libraries": list(libs), "abi": abi, "windows": ability["supportWindowMode"],
                          "canvas": "NativeDrawing", "desktop": ["ArkWeb", "statusBar", "quickBar"],
                          "sha256": hashlib.sha256(args.hap.read_bytes()).hexdigest()}))


if __name__ == "__main__":
    main()
