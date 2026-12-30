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
        require(z.getinfo("ets/modules.abc").file_size > 0, "no compiled ArkTS")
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
        for symbol in ("jian_pc_open", "jian_pc_event", "jian_pc_close"):
            require(any(line.split()[-1:] == [symbol] and "UND" not in line for line in host.splitlines()), symbol)
            require(any(line.split()[-1:] == [symbol] and "UND" in line for line in bridge.splitlines()), symbol)
        for symbol in ("libjian_host_ohos.so", "libnative_window.so", "libace_napi.z.so",
                       "OH_NativeWindow_CreateNativeWindowFromSurfaceId", "OH_NativeWindow_DestroyNativeWindow", "napi_module_register"):
            require(symbol in bridge, symbol)
        print(json.dumps({"bundle": manifest["app"]["bundleName"], "devices": module["deviceTypes"],
                          "native_libraries": list(libs), "abi": abi, "windows": ability["supportWindowMode"],
                          "sha256": hashlib.sha256(args.hap.read_bytes()).hexdigest()}))


if __name__ == "__main__":
    main()
