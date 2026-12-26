use super::*;
use std::io;

#[cfg(windows)]
mod native {
    use super::*;
    use std::mem::{offset_of, size_of};
    use std::os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    };
    use windows_sys::Win32::Storage::FileSystem::*;

    pub fn is_link(m: &Metadata) -> bool {
        m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }

    pub fn open_read(path: &Path) -> Result<File> {
        Ok(File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?)
    }

    pub fn open_for_move(path: &Path) -> Result<File> {
        Ok(File::options()
            .access_mode(DELETE | FILE_READ_DATA | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?)
    }

    pub fn guard_directory(path: &Path) -> Result<File> {
        let dir = File::options()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let meta = dir.metadata()?;
        ensure!(meta.is_dir() && !is_link(&meta), "拒绝目录联接或重解析点");
        Ok(dir)
    }

    fn info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
        let mut data = std::mem::MaybeUninit::uninit();
        // 信息结构由系统完整写入后读取。
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), data.as_mut_ptr()) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(unsafe { data.assume_init() })
    }

    pub fn fingerprint(file: &File) -> Result<String> {
        let data = info(file)?;
        Ok(format!(
            "{:08x}:{:08x}{:08x}:{:08x}{:08x}",
            data.dwVolumeSerialNumber,
            data.nFileIndexHigh,
            data.nFileIndexLow,
            data.ftCreationTime.dwHighDateTime,
            data.ftCreationTime.dwLowDateTime
        ))
    }

    pub fn same_volume(file: &File, dir: &File) -> Result<bool> {
        Ok(info(file)?.dwVolumeSerialNumber == info(dir)?.dwVolumeSerialNumber)
    }

    pub fn rename(
        file: &File,
        _source_dir: &File,
        _target_dir: &File,
        _source: &Path,
        target: &Path,
    ) -> Result<()> {
        let mut name: Vec<u16> = target.as_os_str().encode_wide().collect();
        if name.len() >= 248 {
            name.splice(0..0, r"\\?\".encode_utf16());
        }
        let bytes = name.len() * size_of::<u16>();
        let len = size_of::<FILE_RENAME_INFO>() + bytes;
        let mut buf = vec![0usize; len.div_ceil(size_of::<usize>())];
        // 使用已独占写入和删除的源句柄；结构清零即禁止覆盖。
        unsafe {
            let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
            (*info).FileNameLength = bytes.try_into()?;
            std::ptr::copy_nonoverlapping(
                name.as_ptr(),
                buf.as_mut_ptr()
                    .cast::<u8>()
                    .add(offset_of!(FILE_RENAME_INFO, FileName))
                    .cast::<u16>(),
                name.len(),
            );
            if SetFileInformationByHandle(
                file.as_raw_handle(),
                FileRenameInfo,
                info.cast(),
                len.try_into()?,
            ) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use std::ffi::CString;
    use std::os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    };

    pub fn is_link(m: &Metadata) -> bool {
        m.is_symlink()
    }

    fn open(path: &Path, flags: i32) -> Result<File> {
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | flags)
            .open(path)?;
        let actual = fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
        ensure!(actual == path, "路径已发生变化或包含链接");
        Ok(file)
    }

    pub fn open_read(path: &Path) -> Result<File> {
        open(path, 0)
    }
    pub fn open_for_move(path: &Path) -> Result<File> {
        open_read(path)
    }
    pub fn guard_directory(path: &Path) -> Result<File> {
        open(path, libc::O_DIRECTORY)
    }

    pub fn fingerprint(file: &File) -> Result<String> {
        let meta = file.metadata()?;
        let birth = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|v| v.as_nanos());
        Ok(format!("{}:{}:{birth:?}", meta.dev(), meta.ino()))
    }

    pub fn same_volume(file: &File, dir: &File) -> Result<bool> {
        Ok(file.metadata()?.dev() == dir.metadata()?.dev())
    }

    pub fn rename(
        file: &File,
        source_dir: &File,
        target_dir: &File,
        source: &Path,
        target: &Path,
    ) -> Result<()> {
        let from = CString::new(source.file_name().context("缺少源文件名")?.as_bytes())?;
        let to = CString::new(target.file_name().context("缺少目标文件名")?.as_bytes())?;
        let before = fs::symlink_metadata(source)?;
        let held = file.metadata()?;
        ensure!(
            before.ino() == held.ino()
                && before.dev() == held.dev()
                && before.ctime_nsec() == held.ctime_nsec()
                && before.ctime() == held.ctime(),
            "源文件已被替换"
        );
        // 固定父目录，目标在系统调用时仍须为空。
        if unsafe {
            libc::renameat2(
                source_dir.as_raw_fd(),
                from.as_ptr(),
                target_dir.as_raw_fd(),
                to.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        } != 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }
}

pub use native::*;
