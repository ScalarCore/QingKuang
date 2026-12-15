"""Run after cargo build: python3 tests/portable_smoke.py target/debug/qingkuang
Linux adapters tested with fixtures, never a real screen or an API.
"""
import os
import pathlib
import subprocess
import sys
import tempfile

binary = pathlib.Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as d:
    root = pathlib.Path(d)
    env = dict(PATH=d, TMPDIR=d, DISPLAY=":20", OPENAI_API_KEY="dummy-key",
               QINGKUANG_PROVIDER="openai", DEEPSEEK_API_KEY="unused")
    def tool(name, code):
        f = root / name
        f.write_text("#!/bin/sh\nset -eu\n"
                     "test -z \"${OPENAI_API_KEY-}${DEEPSEEK_API_KEY-}\"\n" + code + "\n")
        f.chmod(0o700)
    def run(*args, success=True):
        p = subprocess.run([binary,*args], env=env, capture_output=True, timeout=5)
        assert (p.returncode == 0) == success, (args,p)
        assert not list(root.glob("qingkuang-*")), "leaked screenshot or request"
        return p.stdout.strip()
    png = r"printf '\211PNG\r\n\032\nfixture'"
    tool("maim", 'test "$1" = -s; ' + png + ' > "$2"')
    tool("xclip", 'test "$*" = "-selection clipboard -t image/png -i"; /bin/cat > "$TMPDIR/clipboard"')
    run()
    dst = root / "带 空格.png"
    run("--save",dst)
    assert dst.read_bytes() == (root / "clipboard").read_bytes()
    dst.write_text("preserve")
    run("--save",dst,success=False)
    assert dst.read_text()=="preserve"
    tool("tesseract", 'test "$2 $3 $4" = "stdout -l eng"; echo Hello')
    assert run("--ocr")==b"Hello"
    tool("curl", r'''test "$1" = -q
test "${PWD##*/}" != ""
case "$*" in *dummy-key*) exit 1;; *https://api.openai.com/v1/chat/completions) :;; *) exit 1;; esac
read -r auth
test "$auth" = "Authorization: Bearer dummy-key"
/bin/grep -q Hello request.json
echo '{"choices":[{"message":{"content":"你好"}}]}' ''')
    assert run("--translate").decode()=="你好"
    env["QINGKUANG_PROVIDER"]="not-real"
    run("--translate", success=False)
    env["WAYLAND_DISPLAY"]="wayland-1"
    tool("slurp", "echo '12,24 240x160'")
    tool("grim", 'test "$1 $2" = "-g 12,24 240x160"; '+png+' > "$3"')
    tool("wl-copy", 'test "$*" = "--type image/png"; /bin/cat > "$TMPDIR/wayland"')
    tool("zenity","echo copy")
    run("--menu")
    assert (root / "wayland").read_bytes()==(root / "clipboard").read_bytes()
    tool("slurp","exit 1")
    run("--save",root / "cancel.png",success=False)
    assert not (root / "cancel.png").exists()
    print("OK: X11 / Wayland adapters, copy, save, OCR, mock HTTPS translation, menu, cancellation, cleanup")
