use crate::http::Request;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicI32, AtomicUsize, Ordering},
        Mutex,
    },
    thread,
};
use zip::ZipArchive;

const WHEEL: &str = "packages/36/b4/3f1c71ce1d3d21078a6a74c5483bfa2b07e41a8d2b8fb1e9993e6a26d8d3/onnxruntime-1.22.0-cp312-cp312-win_amd64.whl";
const MODEL_ROOT: &str = "/models/RapidAI/RapidOCR/resolve/master/";
const MODEL_HOST: &str = "www.modelscope.cn";

struct Source {
    file: &'static str,
    size: u64,
    hash: &'static str,
    model_path: &'static str,
    member: Option<Member<'static>>,
}

struct Member<'a> {
    name: &'static str,
    size: u64,
    hash: &'a str,
}

const SOURCES: [Source; 4] = [
    Source {
        file: "onnxruntime.dll",
        size: 12692233,
        hash: "c0d534a43d1264d1273c2d4f00a5a588fa98d21117a3345b7104fa0bbcaadb9a",
        model_path: "",
        member: Some(Member {
            name: "onnxruntime/capi/onnxruntime.dll",
            size: 14855240,
            hash: "013017fa3ce78faf9d7144b35fe5369668eacd39420f228dcdb1aae6195f47d0",
        }),
    },
    Source {
        file: "det.onnx",
        size: 4819576,
        hash: "4d97c44a20d30a81aad087d6a396b08f786c4635742afc391f6621f5c6ae78ae",
        model_path: "onnx/PP-OCRv5/det/ch_PP-OCRv5_det_mobile.onnx",
        member: None,
    },
    Source {
        file: "rec.onnx",
        size: 16631306,
        hash: "5825fc7ebf84ae7a412be049820b4d86d77620f204a041697b0494669b1742c5",
        model_path: "onnx/PP-OCRv5/rec/ch_PP-OCRv5_rec_mobile.onnx",
        member: None,
    },
    Source {
        file: "dict.txt",
        size: 74012,
        hash: "d1979e9f794c464c0d2e0b70a7fe14dd978e9dc644c0e71f14158cdf8342af1b",
        model_path: "paddle/PP-OCRv5/rec/ch_PP-OCRv5_rec_mobile/ppocrv5_dict.txt",
        member: None,
    },
];

const RUNNING: i32 = 1;
const DONE: i32 = 2;
const FAILED: i32 = 3;
static STATE: AtomicI32 = AtomicI32::new(0);
static PROGRESS: AtomicI32 = AtomicI32::new(0);
static ERROR: Mutex<String> = Mutex::new(String::new());

fn directory() -> io::Result<PathBuf> {
    env::current_exe().map(|path| path.with_file_name("ocr"))
}

struct Scratch(Option<PathBuf>);
impl Scratch {
    fn create(directory: &Path) -> io::Result<(Self, fs::File)> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = directory.join(format!(".qingkuang-{}-{n}.part", std::process::id()));
            match fs::File::create_new(&path) {
                Ok(file) => return Ok((Self(Some(path)), file)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
    }

    fn path(&self) -> &Path {
        self.0.as_deref().expect("file has not been published")
    }

    fn publish(mut self, path: &Path) -> io::Result<()> {
        fs::rename(self.path(), path)?;
        self.0.take();
        Ok(())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

fn verified_copy(
    mut source: impl Read,
    mut destination: impl Write,
    size: u64,
    expected: &str,
    progress: impl Fn(u64),
) -> io::Result<()> {
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0;
    loop {
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        if total > size {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let chunk = &buffer[..count];
        destination.write_all(chunk)?;
        hash.update(chunk);
        progress(total);
    }
    if total != size || format!("{:x}", hash.finalize()) != expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn stage(
    directory: &Path,
    source: impl Read,
    size: u64,
    hash: &str,
    progress: impl Fn(u64),
) -> Result<Scratch, &'static str> {
    let (temp, mut file) = Scratch::create(directory).map_err(|_| "无法写入 ocr 文件夹")?;
    verified_copy(source, &mut file, size, hash, progress).map_err(|err| match err.kind() {
        io::ErrorKind::InvalidData => "文件校验不通过",
        _ => "下载中断或无法写入 ocr 文件夹",
    })?;
    file.sync_all().map_err(|_| "无法写入 ocr 文件夹")?;
    Ok(temp)
}

fn extract(wheel: &Path, directory: &Path, member: &Member<'_>) -> Result<Scratch, &'static str> {
    let file = fs::File::open(wheel).map_err(|_| "无法读取识别模型压缩包")?;
    let mut archive = ZipArchive::new(file).map_err(|_| "无法解压识别模型")?;
    let entry = archive
        .by_name(member.name)
        .map_err(|_| "压缩包缺少 ONNX Runtime")?;
    if entry.size() != member.size {
        return Err("文件校验不通过");
    }
    stage(directory, entry, member.size, member.hash, |_| {})
}

fn download(
    host: &str,
    path: &str,
    directory: &Path,
    source: &Source,
    done: u64,
    total: u64,
) -> Result<Scratch, String> {
    let response = Request {
        agent: "QingKuang",
        method: "GET",
        host,
        path,
        header: "",
        body: &[],
        timeouts_ms: [15000, 15000, 30000, 60000],
    }
    .send()
    .map_err(|_| "网络连接失败")?;
    if response.status != 200 {
        return Err(format!("服务器返回 {}", response.status));
    }
    stage(directory, response, source.size, source.hash, |n| {
        PROGRESS.store(
            ((done + n) * 1000 / total).min(999) as i32,
            Ordering::Relaxed,
        );
    })
    .map_err(str::to_owned)
}

fn install() -> Result<(), String> {
    let directory = directory().map_err(|_| "无法找到 ocr 文件夹")?;
    fs::create_dir_all(&directory).map_err(|_| "无法写入 ocr 文件夹")?;
    let total = SOURCES.iter().map(|source| source.size).sum();
    let mut done = 0;
    for source in &SOURCES {
        let target = directory.join(source.file);
        let (size, hash) = source
            .member
            .as_ref()
            .map_or((source.size, source.hash), |m| (m.size, m.hash));
        let already_installed = fs::File::open(&target)
            .is_ok_and(|file| verified_copy(file, io::sink(), size, hash, |_| {}).is_ok());
        if !already_installed {
            let temp = if let Some(member) = &source.member {
                let wheel = download(
                    "files.pythonhosted.org",
                    &format!("/{WHEEL}"),
                    &directory,
                    source,
                    done,
                    total,
                )
                .or_else(|_| {
                    download(
                        "mirrors.aliyun.com",
                        &format!("/pypi/{WHEEL}"),
                        &directory,
                        source,
                        done,
                        total,
                    )
                })?;
                extract(wheel.path(), &directory, member)?
            } else {
                download(
                    MODEL_HOST,
                    &format!("{MODEL_ROOT}{}", source.model_path),
                    &directory,
                    source,
                    done,
                    total,
                )?
            };
            temp.publish(&target).map_err(|_| "无法写入 ocr 文件夹")?;
        }
        done += source.size;
        PROGRESS.store((done * 1000 / total) as i32, Ordering::Relaxed);
    }
    Ok(())
}

fn finish(result: Result<(), String>) {
    let state = if result.is_ok() { DONE } else { FAILED };
    *ERROR.lock().unwrap_or_else(|poison| poison.into_inner()) = result.err().unwrap_or_default();
    STATE.store(state, Ordering::Release);
}

pub(crate) extern "C" fn installed() -> bool {
    directory().is_ok_and(|dir| SOURCES.iter().all(|s| dir.join(s.file).is_file()))
}

fn remove_models(directory: &Path) -> Result<(), String> {
    for source in &SOURCES {
        let path = directory.join(source.file);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            // A loaded DLL cannot be deleted, only renamed; it goes on the next start.
            Err(_) => fs::rename(
                &path,
                directory.join(format!("{}.{}.old", source.file, std::process::id())),
            )
            .map_err(|_| format!("无法删除 ocr\\{}", source.file))?,
        }
    }
    let _ = fs::remove_dir(directory);
    Ok(())
}

pub(crate) fn uninstall() -> Result<(), String> {
    if STATE.load(Ordering::Acquire) == RUNNING {
        return Err("正在下载，暂时不能卸载".into());
    }
    remove_models(&directory().map_err(|_| "无法找到 ocr 文件夹")?)?;
    STATE.store(0, Ordering::Release);
    Ok(())
}

/// Removes files that were still loaded when the models were uninstalled.
pub(crate) fn cleanup() {
    let Ok(directory) = directory() else { return };
    let Ok(entries) = fs::read_dir(&directory) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.path().extension().is_some_and(|ext| ext == "old") {
            let _ = fs::remove_file(entry.path());
        }
    }
    let _ = fs::remove_dir(&directory);
}

pub(crate) extern "C" fn start() -> bool {
    if STATE
        .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
            (state != RUNNING).then_some(RUNNING)
        })
        .is_err()
    {
        return false;
    }
    PROGRESS.store(0, Ordering::Relaxed);
    if thread::Builder::new()
        .name("OCR models".into())
        .spawn(|| finish(install()))
        .is_err()
    {
        finish(Err("无法启动下载线程".into()));
        return false;
    }
    true
}

pub(crate) extern "C" fn state() -> i32 {
    STATE.load(Ordering::Acquire)
}

pub(crate) extern "C" fn progress() -> i32 {
    PROGRESS.load(Ordering::Relaxed)
}

pub(crate) fn error() -> String {
    ERROR
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

#[cfg(test)]
#[path = "../tests/rust/ocr_install.rs"]
mod tests;
