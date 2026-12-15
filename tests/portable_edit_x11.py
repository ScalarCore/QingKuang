"""Drive the Linux annotation editor on a virtual X display.

    python3 tests/portable_edit_x11.py target/release/qingkuang

Needs Xvfb, xdotool and libxkbcommon-x11 (Debian/Ubuntu: xvfb xdotool
libxkbcommon-x11-0); skips when they are missing. Capture and clipboard tools
are fixtures, as in portable_smoke.py. Real desktops, Wayland and input
methods remain manual checks.
"""
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import zlib

W, H = 320, 200


def png(width, height, rgb):
    raw = b"".join(b"\0" + bytes(rgb) * width for _ in range(height))
    chunk = lambda kind, data: (struct.pack(">I", len(data)) + kind + data
                                + struct.pack(">I", zlib.crc32(kind + data)))
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def decode(data):
    """Pixels of an 8-bit RGB or RGBA PNG as rows of tuples."""
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos, idat = 8, b""
    while pos < len(data):
        (length,), kind = struct.unpack(">I", data[pos:pos + 4]), data[pos + 4:pos + 8]
        body = data[pos + 8:pos + 8 + length]
        if kind == b"IHDR":
            width, height, depth, colour = struct.unpack(">IIBB", body[:10])
            assert depth == 8 and colour in (2, 6), (depth, colour)
        elif kind == b"IDAT":
            idat += body
        pos += 12 + length
    bpp = 4 if colour == 6 else 3
    stride = width * bpp
    raw, rows, prev = zlib.decompress(idat), [], bytearray(stride)
    for y in range(height):
        kind, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - bpp] if i >= bpp else 0
            b, c = prev[i], prev[i - bpp] if i >= bpp else 0
            if kind == 1:
                line[i] = (line[i] + a) & 255
            elif kind == 2:
                line[i] = (line[i] + b) & 255
            elif kind == 3:
                line[i] = (line[i] + (a + b) // 2) & 255
            elif kind == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append([tuple(line[x * bpp:x * bpp + 3]) for x in range(width)])
        prev = line
    return rows


missing = [t for t in ("Xvfb", "xdotool") if not shutil.which(t)]
if missing:
    print("SKIP: needs " + " ".join(missing))
    sys.exit(0)

binary = pathlib.Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as d:
    root = pathlib.Path(d)
    bin_dir = root / "bin"
    bin_dir.mkdir()
    (root / "fixture.png").write_bytes(png(W, H, (255, 255, 255)))
    for name, code in {"maim": 'cp "$FIXTURE" "$2"',
                       "xclip": 'cat > "$OUT/clipboard.png"'}.items():
        f = bin_dir / name
        f.write_text("#!/bin/sh\nset -eu\n" + code + "\n")
        f.chmod(0o700)
    display = ":%d" % (90 + os.getpid() % 9)
    xvfb = subprocess.Popen(["Xvfb", display, "-screen", "0", "1024x768x24"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    xenv = dict(os.environ, DISPLAY=display)

    def xdo(*args):
        subprocess.run(["xdotool", *map(str, args)], env=xenv, check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def session(steps):
        env = dict(PATH=f"{bin_dir}:/usr/bin:/bin", TMPDIR=d, DISPLAY=display,
                   FIXTURE=str(root / "fixture.png"), OUT=d)
        app = subprocess.Popen([binary, "--edit"], env=env, stderr=subprocess.PIPE)
        window = None
        for _ in range(60):
            found = subprocess.run(["xdotool", "search", "--name", "QingKuang"], env=xenv,
                                   capture_output=True, text=True).stdout.split()
            if found:
                window = found[0]
                break
            if app.poll() is not None:
                break
            time.sleep(0.25)
        if window is None:
            app.kill()
            err = app.communicate()[1].decode()
            if "libxkbcommon" in err:
                print("SKIP: " + err.strip().splitlines()[-1])
                return None
            raise AssertionError("editor window did not open: " + err)
        geometry = subprocess.run(["xdotool", "getwindowgeometry", window], env=xenv,
                                  capture_output=True, text=True).stdout
        xdo("windowfocus", window)
        time.sleep(0.4)
        steps(geometry)
        _, err = app.communicate(timeout=10)
        assert not list(root.glob("qingkuang-*")), "leaked screenshot"
        return app.returncode, err.decode()

    try:
        time.sleep(1)

        def draw_rectangle(geometry):
            # Window is at least as wide as the toolbar; the image is centred.
            width = int(geometry.split("Geometry:")[1].split("x")[0])
            ox = (width - W) // 2
            xdo("key", "1")
            xdo("mousemove", ox + 40, 30, "mousedown", "1")
            xdo("mousemove", ox + 120, 80)
            xdo("mousemove", ox + 200, 130, "mouseup", "1")
            time.sleep(0.2)
            xdo("key", "Return")

        result = session(draw_rectangle)
        if result is not None:
            code, err = result
            assert code == 0, err
            rows = decode((root / "clipboard.png").read_bytes())
            assert (len(rows[0]), len(rows)) == (W, H), "copied at capture size"
            red = (0xf5, 0x3f, 0x3f)
            assert rows[80][40] == red and rows[130][120] == red, (rows[80][40], rows[130][120])
            assert rows[80][120] == (255, 255, 255), "only the outline is drawn"
            assert rows[10][10] == (255, 255, 255)
            (root / "clipboard.png").unlink()

            def cancel(_):
                xdo("key", "1")
                xdo("mousemove", 200, 50, "mousedown", "1", "mousemove", 260, 120, "mouseup", "1")
                xdo("key", "Escape")

            code, err = session(cancel)
            assert code != 0 and "cancelled" in err, (code, err)
            assert not (root / "clipboard.png").exists(), "Esc copies nothing"
            print("OK: X11 editor draws, copies at full size, cancels and cleans up")
    finally:
        xvfb.terminate()
