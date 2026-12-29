# Can a screenshot keep a blank spreadsheet cell?

[中文](#中文) · [Download QingKuang](https://github.com/ScalarCore/QingKuang/releases/latest) · [Switch to English](../../README.en.md#start-in-english)

**[Compare the two saved outputs in your browser](https://nerionx.com/en/guides/qingkuang/#ocr-check)** · [中文逐格对照](https://nerionx.com/guides/qingkuang/#ocr-check)

Check what happened to the decimal point or see the date next to a missing city. You can paste your own result for either sample. The page compares the text locally.

**Try it with your own OCR tool.** Open the [full-size test image](table-07.png), select the entire table and copy its text into a blank sheet starting at A1. In QingKuang, press `Ctrl + Shift + A`, drag, then press `O`. The **Copy all** button leaves the result open for checking.

Look at the **Wall clock** row. **D4 should be empty** and **E4 should contain 2026-05-25**. If your spreadsheet has an import dialog, choose tab as the separator, keep consecutive tabs separate and import the columns as text. Dates and decimals can otherwise change during import.

[![Five-column table with no shipping city for a wall clock](table-07.png)](table-07.png)

Try a second check with [table-00](table-00.png). The price of the wool scarf in B2 is **990.12**. We saw `99012` in the [Windows OCR output on this PC](observed/windows-zh/table-00.tsv). Even a neat-looking row needs a check against the image.

## Compare two tables offline

[Open the table checker](https://nerionx.com/en/guides/qingkuang/compare/) · [Single HTML file on GitHub](compare.html)

Select **My tables** and paste two spreadsheet ranges, with the top-left cell of each treated as A1. Choose **Compare cells**. Try removing a tab from a row with an empty field. The checker shows which value moved and which cell disappeared.

For offline use, select **Download offline HTML** in the [guide](https://nerionx.com/en/guides/qingkuang/#ocr-check) or open the file above and click GitHub’s **Download raw file**. Open the saved HTML in your browser. It includes all eight answer keys and both sets of results. JavaScript runs locally without dependencies. No OCR models are loaded.

Use plain tab-separated text without tabs or newlines inside a field. Each box accepts up to 50,000 cells and 500,000 characters. Extra cells are reported separately. Clear both boxes before closing a shared browser.

## Inspect the results without installing an OCR model

There are eight synthetic test images, four in English and four in Simplified Chinese. The [answer key](truth.txt) has 40 header cells and 270 data cells, including six blanks. The matching `.clean.png` files are backgrounds for the text-removal test. No customer data is used.

| On this PC, 2026-12-29 UTC | Exact text at expected address | After benchmark normalization | Blanks in place |
| --- | ---: | ---: | ---: |
| [Optional PP-OCRv5](observed/ppocr/) | 307/310 | 307/310 | 6/6 |
| [Windows OCR in QingKuang](observed/windows-zh/) | 160/310 | 182/310 | 6/6 |

Windows 10 x64 build 19045 had only the `zh-Hans-CN` Windows OCR recognizer installed. QingKuang [tries that language first](../../src/windows_ocr.rs). These are two paths through one app on one PC. They do not predict results with an English recognizer, other inputs or another app.

All three PP-OCRv5 differences here were headers. In table-02, C1 became `stock` instead of `Stock`. In table-07, B1 read `Prce` and E1 read `[aew`. Both paths returned 62 rows of five cells in total.

From the repository root, use Python 3.8+ to compare the saved UTF-8 TSV files. The checker needs no packages or network connection.

```powershell
python -X utf8 docs/ocr-check/check.py
python -X utf8 docs/ocr-check/check.py -v docs/ocr-check/observed/ppocr
```

To try another tool, save its raw output for each input as `table-00.tsv` through `table-07.tsv` in a new folder and pass that folder as the argument. Avoid re-saving with a spreadsheet first. The checker compares the original strings at each address, counts a missing field as a mismatch even for a blank, and reports extra cells separately.

## Run the recognition test on Windows

We used the [v0.1.4 code](https://github.com/ScalarCore/QingKuang/tree/v0.1.4), Rust GNU 1.100.0 with `dlltool.exe` on PATH, ONNX Runtime 1.22.0 and the [four files verified by the app](../../src/ocr_models.rs). The release tag predates these fixtures. Use the current checkout for the sample files.

Download the optional model from Settings → OCR. Set `QINGKUANG_OCR` to the directory containing `det.onnx`, `rec.onnx`, `dict.txt` and `onnxruntime.dll`. The example assumes that directory is `ocr` at the root of the checkout.

```powershell
$env:QINGKUANG_OCR = (Resolve-Path .\ocr).Path
$env:QINGKUANG_BENCHMARK = (Resolve-Path .\docs\ocr-check).Path
$env:QINGKUANG_BENCHMARK_SHOW = '1'
cargo test --locked --target x86_64-pc-windows-gnu --lib accuracy_speed_and_removal -- --ignored --nocapture --test-threads=1
```

The [Rust benchmark](../../tests/rust/benchmark.rs) runs each path three times per image and scores the last read. Its whole-cell score ignores whitespace, folds full-width ASCII and a few punctuation variants, and treats absent values as empty. The command prints a summary. It does not overwrite the saved outputs.

<details>
<summary>How the raw TSV files were captured</summary>

In a separate copy of the test, we added the following write immediately before `let before = (score.errors, score.cells - score.good_cells);` and saved the last result for each path. Engine 0 is PP-OCRv5. Engine 1 is Windows OCR. The observed folders use the original table names, UTF-8 and LF line endings.

```rust
fs::write(folder.join(format!("{name}-{engine}.tsv")), String::from_utf16_lossy(&result.assemble(false).0).as_bytes()).unwrap();
```

</details>

## 中文

[比较两份表格](https://nerionx.com/en/guides/qingkuang/compare/) · [在中文指南下载单文件离线版](https://nerionx.com/guides/qingkuang/#ocr-check)

打开后选 **My tables**，把原表和识别结果分别粘贴到 **Expected** 和 **Actual**，点 **Compare cells**。按 A1 起始地址逐格对照，空格、空单元格和缺列分开处理。每个输入框最多 5 万个单元格、50 万个字符。使用制表符分列，单元格内部不要带制表符或换行。页面内置 8 张表的答案和 16 份识别结果，在本地对照，不运行 OCR。

[打开样例图](table-07.png)，按 `Ctrl + Shift + A` 框选整个表格，按 `O` 识别，点击「复制全部」，从空表 A1 粘贴。看第四行，D4 发货地应为空，日期应在 E4。再用[另一张图](table-00.png)检查 B2 的价格是否为 `990.12`。导入时按制表符分列，保留连续的分隔符，先按文本核对。

8 张合成表格共 310 个单元格。本机增强模型逐格完全匹配 307 个，三处误读都在表头。系统 OCR 只安装了简体中文识别语言，完全匹配 160 个。两条路径都保留了 6 个空白格。样本和语言环境有限，不能据此推算其他电脑上的准确率。可对照[答案](truth.txt)、[原始结果](observed/)及上方复测命令。
