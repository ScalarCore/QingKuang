# 长截图要留多少重叠？

[English](#english) · [操作实录](https://www.bilibili.com/video/BV1SP2gzVEsX/?t=8) · [拼接源码](../src/stitch.rs)

框住滚动区域，按 **L**，向下滚动。右侧预览里出现下一段之后再继续。完成时点对勾复制。如果预览里的文字断了或重复了，按 Esc 重新框选，尽量避开固定侧栏，每次少滚一点。

## 一张图，十种步长

拿官网的[海岸路线图](https://qingkuang.nerionx.com/screens/full-scroll.webp)做个实验。先把图解码一次，从同一幅图里裁出多张 1010 × 736 的画面，依次交给轻框的拼接模块。最后核对输出尺寸和每一个像素。

| 每次下移（像素） | 两帧重叠（像素） | 结果 |
| --- | --- | --- |
| 64、120、160、192、240、320、384、480 | 672 至 256 | 这八组输出都和原图完全相同 |
| 640 | 96 | 第二帧对齐出错，第三帧无法匹配 |
| 736 | 0 | 没有重叠，第二帧无法匹配 |

这是单张静态图片的离线实验。480 不是通用阈值。卡片布局太相似、画面里有动画或滚动过程中重新排版，都可能影响拼接。实验用的是网页上的 WebP 版本，视频里对比文件大小用的是同一场景原始 PNG，两个文件的字节数不同。

## English

Select a region, press **L**, then scroll down. Check the preview before scrolling again. Click the check mark to copy. If a row is missing or duplicated, press Esc, select just the scrolling content and use smaller steps.

Can the stitcher recover a known image? We decoded the [coastal itinerary](https://qingkuang.nerionx.com/screens/full-scroll.webp) once and fed it overlapping 1010 × 736 crops. At steps of 64, 120, 160, 192, 240, 320, 384 and 480 pixels the output matched all 2,682,560 pixels. At 640 the second frame aligned incorrectly and the third failed to match. At 736 there was no overlap. These are results for one static image, not a universal cutoff. The site uses WebP. The [video](https://youtu.be/VihlXxjdUpk) compares the size of the original PNG with the portable ZIP.

## 复现 / Reproduce

从仓库根目录运行，使用 Rust 2021 或更新工具链、Python 3、requests 和 Pillow。把下方代码分别保存为仓库根目录下的 `sample.py` 和 `scroll_check.rs`。也可以在临时检出里操作。实验只用拼接模块，无需启动截图程序。

Use a scratch checkout of this repository with Rust, Python 3, requests and Pillow. Save the two snippets as `sample.py` and `scroll_check.rs` in the checkout root. No running application or desktop access is needed.

```python
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import requests
from PIL import Image

url = "https://qingkuang.nerionx.com/screens/full-scroll.webp"
response = requests.get(url, timeout=20)
response.raise_for_status()
data = response.content
if sha256(data).hexdigest() != "495894fd1d4ca29014fe47e76615986d98255f82651ae84f7702fea863d80935":
    raise ValueError("The sample image changed")
image = Image.open(BytesIO(data)).convert("RGBA")
assert image.size == (1010, 2656)
Path("sample.bgra").write_bytes(image.tobytes("raw", "BGRA"))
```

```rust
#[path = "src/stitch.rs"]
mod stitch;
use stitch::{Feed, Stitch};

fn main() {
    let (w, height, h) = (1010, 2656, 736);
    let bytes = std::fs::read("sample.bgra").unwrap();
    assert_eq!(bytes.len(), w * height * 4);
    let pixels: Vec<u32> = bytes.chunks_exact(4)
        .map(|p| u32::from_le_bytes(p.try_into().unwrap()))
        .collect();
    for step in [64, 120, 160, 192, 240, 320, 384, 480, 640, 736] {
        let mut s = Stitch::default();
        let mut y = 0;
        loop {
            let result = s.feed(&pixels[y*w..(y+h)*w], w, h);
            if result != Feed::Added || y == height - h {
                print!("step={step}, last={result:?}, height={}, ", s.height());
                break;
            }
            y = (y + step).min(height - h);
        }
        let identical = s.width() == w && s.height() == height &&
            (0..height).all(|n| s.row(n) == Some(&pixels[n*w..(n+1)*w]));
        println!("identical={identical}");
    }
}
```

```powershell
python sample.py
rustc --edition 2021 -O scroll_check.rs
.\scroll_check.exe
```

基线 / Baseline [425d750](https://github.com/ScalarCore/QingKuang/tree/425d75085318fa60c8c642bab4910fb806c9ba55) · Windows x64 · rustc 1.100.0

If you find a different result, please include the app, display scale and approximate scroll distance in a [report](https://github.com/ScalarCore/QingKuang/issues). Use public examples and leave private screenshots out.
