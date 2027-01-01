//! One explicitly trusted executable per call. The host supplies the reviewed
//! image and validates the returned JSON. A private working directory, minimal
//! environment and scoped process lifetime do not restrict OS permissions.

use std::io::{self, Read, Write};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const MAX_IMAGE: usize = 64 * 1024 * 1024;
const MAX_REQUEST: usize = 32 * 1024 * 1024;
const MAX_REPLY: usize = 1024 * 1024;
const CHUNK: usize = 64 * 1024;

pub(super) fn run(
    image: &[u8],
    request: &[u8],
    cancelled: &std::sync::atomic::AtomicBool,
    deadline: std::time::Instant,
) -> Result<Vec<u8>, String> {
    let check = || {
        if cancelled.load(Ordering::Relaxed) {
            Err(io::Error::other("Script cancelled."))
        } else if Instant::now() >= deadline {
            Err(io::Error::other("Script timed out."))
        } else {
            Ok(())
        }
    };
    check().map_err(|e| e.to_string())?;
    validate_sizes(image.len(), request.len())?;

    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        target_os = "linux",
        target_os = "macos"
    ))]
    {
        let mut builder = tempfile::Builder::new();
        builder.prefix("velto-process-").rand_bytes(16);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let directory = builder
            .tempdir()
            .map_err(|e| format!("Cannot create extension working directory: {e}"))?;
        let (child, stdin, stdout) = platform::spawn(directory.path(), image, check)
            .map_err(|e| format!("Cannot start Rust extension process: {e}"))?;
        let result = exchange(stdin, stdout, request, || child.exited(), check);
        drop(child);
        let cleanup = directory.close();
        check().map_err(|e| e.to_string())?;
        let reply = result.map_err(|e| format!("Rust extension process failed: {e}"))?;
        cleanup.map_err(|e| format!("Cannot remove extension working directory: {e}"))?;
        Ok(reply)
    }

    #[cfg(not(any(
        all(windows, target_arch = "x86_64"),
        target_os = "linux",
        target_os = "macos"
    )))]
    Err("Rust extension processes are unsupported on this platform.".into())
}

fn validate_sizes(image: usize, request: usize) -> Result<(), String> {
    if !(1..=MAX_IMAGE).contains(&image) {
        return Err("Rust extension executable must be nonempty and at most 64 MiB.".into());
    }
    if !(1..=MAX_REQUEST).contains(&request) {
        return Err("Rust extension request must be nonempty and at most 32 MiB.".into());
    }
    Ok(())
}

// Reopen read-only for execution. Verify the exact snapshot again across
// that transition and keep the verified file open through process creation.
fn verify(mut file: impl Read, image: &[u8], check: impl Fn() -> io::Result<()>) -> io::Result<()> {
    let mut buffer = [0; CHUNK];
    for chunk in image.chunks(buffer.len()) {
        check()?;
        file.read_exact(&mut buffer[..chunk.len()])?;
        if &buffer[..chunk.len()] != chunk {
            return Err(io::Error::other("Staged executable changed."));
        }
    }
    if file.read(&mut buffer[..1])? != 0 {
        return Err(io::Error::other("Staged executable grew."));
    }
    Ok(())
}

fn pending(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

// Both host ends are nonblocking. Service at most one chunk per direction
// before checking the deadline again, even if stdout is continuously readable.
fn exchange(
    stdin: impl Write,
    mut stdout: impl Read,
    request: &[u8],
    mut exited: impl FnMut() -> io::Result<bool>,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<Vec<u8>> {
    let header = (request.len() as u32).to_le_bytes();
    let mut stdin = Some(stdin);
    let mut sent = 0;
    let mut reply = Vec::new();
    let mut length = [0; 4];
    let mut received = 0;
    let mut eof = false;
    loop {
        check()?;
        let done = exited()?;
        let mut progress = false;
        if let Some(writer) = &mut stdin {
            if done {
                return Err(io::Error::other("Exited before the request was sent."));
            }
            let bytes = if sent < 4 {
                &header[sent..]
            } else {
                &request[sent - 4..]
            };
            match writer.write(&bytes[..bytes.len().min(CHUNK)]) {
                Ok(n) => {
                    sent += n;
                    progress = n != 0;
                    if sent == request.len() + 4 {
                        stdin = None;
                    }
                }
                Err(e) if pending(&e) => {}
                Err(e) => return Err(e),
            }
        }
        if !eof {
            // Read only the declared body and probe exactly one byte for EOF.
            let mut extra = [0];
            let complete = received == 4 + reply.len();
            let buffer = if received < 4 {
                &mut length[received..]
            } else if complete {
                &mut extra[..]
            } else {
                &mut reply[received - 4..]
            };
            let count = buffer.len().min(CHUNK);
            match stdout.read(&mut buffer[..count]) {
                Ok(0) if complete => eof = true,
                Ok(0) => return Err(io::Error::other("Truncated response frame.")),
                Ok(_) if complete => return Err(io::Error::other("Unexpected trailing stdout.")),
                Ok(n) => {
                    received += n;
                    progress = true;
                    if received == 4 {
                        let size = u32::from_le_bytes(length) as usize;
                        if !(1..=MAX_REPLY).contains(&size) {
                            return Err(io::Error::other(
                                "Response must be nonempty and at most 1 MiB.",
                            ));
                        }
                        reply.resize(size, 0);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && done => {
                    return Err(io::Error::other("Stdout remained open after process exit."));
                }
                Err(e) if pending(&e) => {}
                Err(e) => return Err(e),
            }
        }
        if done && eof {
            check()?;
            return Ok(reply);
        }
        if !progress {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod platform {
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::mem::{size_of, size_of_val};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_SHARING_VIOLATION, ERROR_USER_MAPPED_FILE,
        HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Pipes::{
        CreatePipe, PIPE_NOWAIT, PeekNamedPipe, SetNamedPipeHandleState,
    };
    use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
        InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
        UpdateProcThreadAttribute, WaitForSingleObject,
    };

    fn success(value: i32) -> io::Result<()> {
        if value == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn pipe() -> io::Result<(File, File)> {
        let (mut reader, mut writer) = (null_mut(), null_mut());
        // SAFETY: CreatePipe initializes two distinct non-inheritable handles on success.
        unsafe {
            success(CreatePipe(&mut reader, &mut writer, null(), 256 * 1024))?;
            Ok((File::from_raw_handle(reader), File::from_raw_handle(writer)))
        }
    }

    pub(super) struct Output(File);

    impl Read for Output {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            // This end has a single reader. No other read can drain the bytes
            // between the peek and the synchronous read.
            let mut available = 0;
            // SAFETY: only the count is requested from a live pipe handle.
            let peek = unsafe {
                PeekNamedPipe(
                    self.0.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut available,
                    null_mut(),
                )
            };
            if peek == 0 {
                let error = io::Error::last_os_error();
                return if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                    Ok(0)
                } else {
                    Err(error)
                };
            }
            if available == 0 {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let count = bytes.len().min(available as usize);
            self.0.read(&mut bytes[..count])
        }
    }

    pub(super) struct Child {
        process: OwnedHandle,
        job: OwnedHandle,
        image: PathBuf,
        _directory_lock: File,
    }

    impl Child {
        pub(super) fn exited(&self) -> io::Result<bool> {
            let process = self.process.as_raw_handle();
            // SAFETY: the owned process handle stays live through both calls.
            unsafe {
                match WaitForSingleObject(process, 0) {
                    WAIT_TIMEOUT => return Ok(false),
                    WAIT_OBJECT_0 => {}
                    _ => return Err(io::Error::last_os_error()),
                }
                let mut code = 0;
                success(GetExitCodeProcess(process, &mut code))?;
                if code != 0 {
                    return Err(io::Error::other(format!("Exited with status {code}.")));
                }
            }
            Ok(true)
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            // A descendant can keep the working directory open even after
            // the leader exits. Bound cleanup separately from the call.
            let budget = Duration::from_secs(1);
            let end = Instant::now() + budget;
            let job = self.job.as_raw_handle();
            // Termination is asynchronous. Job accounting can reach zero
            // before the process has finished releasing its executable.
            // SAFETY: both owned handles belong to this invocation.
            unsafe {
                TerminateJobObject(job, 1);
                WaitForSingleObject(self.process.as_raw_handle(), budget.as_millis() as u32);
            }
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            while Instant::now() < end {
                // SAFETY: the buffer matches the requested information class.
                let result = unsafe {
                    QueryInformationJobObject(
                        job,
                        JobObjectBasicAccountingInformation,
                        std::ptr::from_mut(&mut info).cast(),
                        size_of_val(&info) as u32,
                        null_mut(),
                    )
                };
                if result == 0 || info.ActiveProcesses == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            retry_image_removal(end, || std::fs::remove_file(&self.image));
        }
    }

    // A descendant can still have the same image mapped. Retry only this file
    // while its directory is pinned. TempDir::close checks the final cleanup.
    pub(super) fn retry_image_removal(end: Instant, mut remove: impl FnMut() -> io::Result<()>) {
        while let Err(error) = remove() {
            if Instant::now() >= end
                || !matches!(
                    error.raw_os_error().map(|code| code as u32),
                    Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_USER_MAPPED_FILE)
                )
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn new_job() -> io::Result<OwnedHandle> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: unnamed job, non-inheritable handle, matching information class and size.
        unsafe {
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = OwnedHandle::from_raw_handle(job);
            success(SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                size_of_val(&info) as u32,
            ))?;
            Ok(job)
        }
    }

    // The attribute list requires pointer-aligned storage. Its values borrow
    // the handle arrays through CreateProcessW and list destruction.
    struct Attributes(Vec<usize>);

    impl Drop for Attributes {
        fn drop(&mut self) {
            // SAFETY: the buffer was initialized and has not been resized.
            unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) }
        }
    }

    fn environment(directory: &Path) -> io::Result<Vec<u16>> {
        let mut root = vec![0; 32768];
        // SAFETY: the buffer length is in UTF-16 code units.
        let n = unsafe { GetSystemWindowsDirectoryW(root.as_mut_ptr(), root.len() as u32) };
        if n == 0 || n as usize >= root.len() {
            return Err(io::Error::last_os_error());
        }
        let mut env: Vec<u16> = "SystemRoot=".encode_utf16().collect();
        env.extend_from_slice(&root[..n as usize]);
        for key in ["\0TEMP=", "\0TMP="] {
            env.extend(key.encode_utf16());
            env.extend(directory.as_os_str().encode_wide());
        }
        env.extend([0, 0]);
        Ok(env)
    }

    fn stage(path: &Path, image: &[u8], check: impl Fn() -> io::Result<()>) -> io::Result<File> {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(path)?;
        for chunk in image.chunks(super::CHUNK) {
            check()?;
            file.write_all(chunk)?;
        }
        drop(file);
        // Windows cannot execute an image open for writing. Recheck the
        // reopened file while denying writes and replacement through launch.
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)?;
        super::verify(&locked, image, check)?;
        Ok(locked)
    }

    pub(super) fn spawn(
        directory: &Path,
        image: &[u8],
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<(Child, File, Output)> {
        let directory = std::path::absolute(directory)?;
        let directory_lock = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&directory)?;
        let path = directory.join("extension.exe");
        let _image_lock = stage(&path, image, &check)?;
        let exe: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut command: Vec<u16> = "extension.exe\0".encode_utf16().collect();
        let cwd: Vec<u16> = directory.as_os_str().encode_wide().chain([0]).collect();
        let env = environment(&directory)?;
        let job = new_job()?;
        let (input, writer) = pipe()?;
        let (reader, output) = pipe()?;
        let stderr = OpenOptions::new().write(true).open(r"\\.\NUL")?;
        let handles = [
            input.as_raw_handle(),
            output.as_raw_handle(),
            stderr.as_raw_handle(),
        ];
        let jobs = [job.as_raw_handle()];
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: the attribute storage, handles, strings and mutable startup
        // buffers are live until CreateProcessW returns. Inheritance is an
        // explicit allowlist. Assign the job atomically, before any code runs.
        unsafe {
            success(SetNamedPipeHandleState(
                writer.as_raw_handle(),
                &PIPE_NOWAIT,
                null(),
                null(),
            ))?;
            let mut size = 0;
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size);
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
            let list = storage.as_mut_ptr().cast();
            success(InitializeProcThreadAttributeList(list, 2, 0, &mut size))?;
            let _attributes = Attributes(storage);
            for handle in handles {
                success(SetHandleInformation(
                    handle,
                    HANDLE_FLAG_INHERIT,
                    HANDLE_FLAG_INHERIT,
                ))?;
            }
            for (attribute, values) in [
                (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles[..]),
                (PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs[..]),
            ] {
                success(UpdateProcThreadAttribute(
                    list,
                    0,
                    attribute as usize,
                    values.as_ptr().cast(),
                    size_of_val(values),
                    null_mut(),
                    null(),
                ))?;
            }
            let mut startup = STARTUPINFOEXW::default();
            startup.lpAttributeList = list;
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = handles[0];
            startup.StartupInfo.hStdOutput = handles[1];
            startup.StartupInfo.hStdError = handles[2];
            check()?;
            success(CreateProcessW(
                exe.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
                env.as_ptr().cast(),
                cwd.as_ptr(),
                std::ptr::from_ref(&startup).cast(),
                &mut info,
            ))?;
            drop(OwnedHandle::from_raw_handle(info.hThread));
            let process = OwnedHandle::from_raw_handle(info.hProcess);
            let child = Child {
                process,
                job,
                image: path,
                _directory_lock: directory_lock,
            };
            Ok((child, writer, Output(reader)))
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod platform {
    use rustix::fs::{OFlags, fcntl_setfl};
    use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
    use std::ffi::{CString, c_char, c_int};
    use std::fs::{File, Permissions};
    use std::io::{self, PipeReader, PipeWriter, Write};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::{Command, Stdio};

    pub(super) struct Child(std::process::Child);

    impl Child {
        pub(super) fn exited(&self) -> io::Result<bool> {
            // Leave the leader waitable until group cleanup. Reaping it here
            // could allow an unrelated process to reuse its group ID.
            let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
            match waitid(WaitId::Pid(Pid::from_child(&self.0)), options) {
                Ok(None) | Err(rustix::io::Errno::INTR) => Ok(false),
                Ok(Some(status)) if status.exit_status() == Some(0) => Ok(true),
                Ok(Some(status)) => Err(io::Error::other(format!("Abnormal exit: {status:?}"))),
                Err(error) => Err(error.into()),
            }
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            let leader = Pid::from_child(&self.0);
            let _ = kill_process_group(leader, Signal::KILL);
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[cfg(target_os = "linux")]
    fn mark_close_on_exec() -> io::Result<()> {
        use std::ffi::c_long;
        unsafe extern "C" {
            fn syscall(number: c_long, ...) -> c_long;
        }
        // Linux 5.11+. Keep the std spawn error channel alive until execve.
        const SYS_CLOSE_RANGE: c_long = 436;
        const CLOSE_RANGE_CLOEXEC: u32 = 1 << 2;
        if !cfg!(any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            target_arch = "x86",
            target_arch = "arm",
            target_arch = "riscv64"
        )) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        // SAFETY: only integral arguments, in the forked child after stdio setup.
        if unsafe { syscall(SYS_CLOSE_RANGE, 3u32, u32::MAX, CLOSE_RANGE_CLOEXEC) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn descriptor_limit() -> io::Result<c_int> {
        use std::ffi::c_void;
        unsafe extern "C" {
            fn sysctlbyname(
                name: *const c_char,
                value: *mut c_void,
                size: *mut usize,
                new_value: *mut c_void,
                new_size: usize,
            ) -> c_int;
        }
        // A lowered soft limit can exclude descriptors already open. Query
        // the kernel's per-process ceiling before forking.
        let mut limit: c_int = 0;
        let mut size = std::mem::size_of_val(&limit);
        // SAFETY: read one integer into the provided buffer, without setting it.
        let result = unsafe {
            sysctlbyname(
                c"kern.maxfilesperproc".as_ptr(),
                std::ptr::from_mut(&mut limit).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if result != 0 || limit < 3 {
            return Err(io::Error::last_os_error());
        }
        Ok(limit)
    }

    #[cfg(target_os = "macos")]
    fn mark_close_on_exec(limit: c_int) -> io::Result<()> {
        unsafe extern "C" {
            fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
        }
        const F_SETFD: c_int = 2;
        const FD_CLOEXEC: c_int = 1;
        for fd in 3..limit {
            // SAFETY: only integral arguments. Ignore gaps in the descriptor table.
            if unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC) } < 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(rustix::io::Errno::BADF.raw_os_error()) {
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    pub(super) fn spawn(
        directory: &Path,
        image: &[u8],
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<(Child, PipeWriter, PipeReader)> {
        let directory = std::path::absolute(directory)?;
        if image.starts_with(b"#!") {
            return Err(io::Error::other("Expected a native executable."));
        }
        #[cfg(target_os = "linux")]
        let mut file = tempfile::tempfile_in(&directory)?;
        #[cfg(target_os = "macos")]
        let mut file = File::create_new(directory.join("extension"))?;
        for chunk in image.chunks(super::CHUNK) {
            check()?;
            file.write_all(chunk)?;
        }
        file.set_permissions(Permissions::from_mode(0o500))?;
        #[cfg(target_os = "linux")]
        let (path, executable_file) = {
            use std::os::fd::AsRawFd;
            // The anonymous inode stays pinned by a read-only descriptor. Drop
            // the writer before execve to avoid ETXTBSY.
            let name = format!("/proc/self/fd/{}", file.as_raw_fd());
            let reader = File::open(name)?;
            drop(file);
            let path = format!("/proc/self/fd/{}", reader.as_raw_fd());
            (std::path::PathBuf::from(path), reader)
        };
        #[cfg(target_os = "macos")]
        let (path, executable_file) = {
            drop(file);
            let path = directory.join("extension");
            let reader = File::open(&path)?;
            (path, reader)
        };
        super::verify(&executable_file, image, &check)?;

        let (input, writer) = io::pipe()?;
        let (reader, output) = io::pipe()?;
        fcntl_setfl(&writer, OFlags::NONBLOCK)?;
        fcntl_setfl(&reader, OFlags::NONBLOCK)?;
        let temp = CString::new([&b"TMPDIR="[..], directory.as_os_str().as_bytes()].concat())?;
        let mut command = Command::new(&path);
        command
            .current_dir(directory)
            .env_clear()
            .stdin(input)
            .stdout(output)
            .stderr(Stdio::null());
        unsafe extern "C" {
            fn execve(
                path: *const c_char,
                argv: *const *const c_char,
                env: *const *const c_char,
            ) -> c_int;
        }
        let executable = CString::new(path.as_os_str().as_bytes())?;
        #[cfg(target_os = "macos")]
        let limit = descriptor_limit()?;
        // SAFETY: no allocation or locks in the post-fork child. All strings
        // live through execve. Calling it directly avoids execvp's shell
        // fallback for malformed executables.
        unsafe {
            command.pre_exec(move || {
                rustix::process::setsid()?;
                #[cfg(target_os = "linux")]
                mark_close_on_exec()?;
                #[cfg(target_os = "macos")]
                mark_close_on_exec(limit)?;
                let argv = [executable.as_ptr(), std::ptr::null()];
                let env = [temp.as_ptr(), std::ptr::null()];
                execve(executable.as_ptr(), argv.as_ptr(), env.as_ptr());
                Err(io::Error::last_os_error())
            });
        }
        check()?;
        let child = Child(command.spawn()?);
        Ok((child, writer, reader))
    }
}

#[cfg(test)]
mod tests;
