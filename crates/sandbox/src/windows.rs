//! The sandbox on Windows: the user's own access token at low integrity.
//!
//! Windows has no sandbox an ordinary user can put one program in the way Seatbelt or
//! bubblewrap do, but every process and file has an *integrity level*, and a process may not
//! change what has a higher one (nor read it, where its label says so). Commands run with the
//! user's token at **low** integrity, with its privileges dropped, while
//! the user's files are **medium** (the default). Pistachio labels what the rules open
//! ([`plan`]):
//!
//! - the project, the folders that may be changed and the command's own temporary folder get
//!   the low label, so commands may change them (and what they make in them is low too);
//! - hidden paths (keys and logins) get the medium label that lower levels may neither read nor
//!   write, so commands can't read them; the user's programs, at medium, are not affected.
//!
//! What it can't do: keep the rest of the home folder from being read (low processes read what
//! the user may; denying that would mean labelling every file of the home folder), block the
//! network for one program (that needs administrator rights for a firewall rule), so commands
//! keep it ([`crate::Status::network`] is `false`). A restricted token (restricting SIDs) would
//! keep files private, but Git Bash, the shell pi runs commands in on Windows, can't start in
//! one: MSYS can't open the pipes it makes for itself. Labels stay on the folders until they're
//! no longer open; the first command in a big folder waits while Windows labels everything in it.
//! A job object ends everything the command started when the helper ends.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::policy::Policy;

/// What the project's SID gets on a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    Write,
    Deny,
}

/// One permission the project's SID needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub path: PathBuf,
    pub access: Access,
}

/// A short name for the project's own files (its temporary folder, what was granted).
pub fn short_id(project: &Path) -> String {
    let hash = Sha256::digest(project.to_string_lossy().to_lowercase().as_bytes());
    hash.iter().take(8).fold(String::new(), |mut text, byte| {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// The project's temporary folder, in place of the user's (which is in the home folder and
/// holds other programs' files): `<sandbox dir>/windows/temp/<id>`.
pub fn temp_dir(dir: &Path, project: &Path) -> PathBuf {
    dir.join("windows").join("temp").join(short_id(project))
}

/// How grants are made: integrity labels.
pub const SCHEME: &str = "integrity-labels";

/// The labels `policy` needs, given the project's temporary folder `temp`. The system's
/// temporary folders are left out (`temp` takes their place), and so is what doesn't exist:
/// a folder made later is labelled on the next command. Every hidden path is denied, as low
/// commands read the whole home folder otherwise.
pub fn plan(policy: &Policy, temp: &Path, system_temp: &[PathBuf]) -> Vec<Grant> {
    let mut grants: Vec<Grant> = Vec::new();
    let add = |path: &Path, access: Access, grants: &mut Vec<Grant>| {
        if !path.exists() || grants.iter().any(|grant| same(&grant.path, path)) {
            return;
        }
        grants.push(Grant {
            path: path.to_path_buf(),
            access,
        });
    };
    add(temp, Access::Write, &mut grants);
    for path in &policy.writable {
        if system_temp.iter().any(|system| same(system, path)) {
            continue;
        }
        add(path, Access::Write, &mut grants);
    }
    for path in &policy.readable {
        add(path, Access::Read, &mut grants);
    }
    for hidden in &policy.hidden {
        add(hidden, Access::Deny, &mut grants);
    }
    grants
}

/// What was granted before and is no longer wanted, or wanted with other access: to take back.
pub fn stale(before: &[Grant], now: &[Grant]) -> Vec<PathBuf> {
    before
        .iter()
        .filter(|old| {
            !now.iter()
                .any(|new| new.access == old.access && same(&new.path, &old.path))
        })
        .map(|old| old.path.clone())
        .collect()
}

/// Windows compares paths without case.
fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// What was labelled for a project: `<sandbox dir>/windows/grants/<id>.json`. `scheme` is
/// [`SCHEME`]; a record of another kind of grant is started again.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Record {
    #[serde(alias = "sid")]
    pub scheme: String,
    pub grants: Vec<Grant>,
}

impl Record {
    pub fn path(dir: &Path, project: &Path) -> PathBuf {
        dir.join("windows")
            .join("grants")
            .join(format!("{}.json", short_id(project)))
    }

    pub fn load(dir: &Path, project: &Path) -> Self {
        std::fs::read_to_string(Self::path(dir, project))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Saves it whole or not at all (helpers may run at the same time).
    pub fn save(&self, dir: &Path, project: &Path) -> std::io::Result<()> {
        let path = Self::path(dir, project);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(
            &temp,
            serde_json::to_vec(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(temp, path)
    }
}

/// One argument as Windows programs split their command line (the rules of the C runtime's
/// `CommandLineToArgvW`): quoted when it has spaces, tabs or quotes or is empty; backslashes
/// doubled only before a quote.
pub fn quote_arg(arg: &OsStr, out: &mut String) {
    let arg = arg.to_string_lossy();
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\u{b}', '"']) {
        out.push_str(&arg);
        return;
    }
    out.push('"');
    let mut backslashes = 0;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            other => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(other);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
}

/// The command line of `program` with `args`.
pub fn command_line(program: &OsStr, args: &[OsString]) -> String {
    let mut line = String::new();
    quote_arg(program, &mut line);
    for arg in args {
        line.push(' ');
        quote_arg(arg, &mut line);
    }
    line
}

/// The environment `base` with `changes` (`None` removes), names compared without case and
/// sorted as Windows wants them.
pub fn environment(
    base: impl IntoIterator<Item = (OsString, OsString)>,
    changes: impl IntoIterator<Item = (OsString, Option<OsString>)>,
) -> Vec<(OsString, OsString)> {
    let mut vars: Vec<(OsString, OsString)> = base.into_iter().collect();
    for (name, value) in changes {
        let key = name.to_string_lossy().to_uppercase();
        vars.retain(|(existing, _)| existing.to_string_lossy().to_uppercase() != key);
        if let Some(value) = value {
            vars.push((name, value));
        }
    }
    vars.sort_by_key(|(name, _)| name.to_string_lossy().to_uppercase());
    vars
}

/// `program` found the way a shell would: as it is when it names a folder, else in `path`'s
/// folders with the extensions of `pathext`.
pub fn find_program(program: &OsStr, path: Option<&OsStr>, pathext: Option<&OsStr>) -> PathBuf {
    let given = Path::new(program);
    if given.components().count() > 1 || given.is_absolute() {
        return given.to_path_buf();
    }
    let extensions: Vec<String> = pathext
        .map(|exts| {
            exts.to_string_lossy()
                .split(';')
                .filter(|ext| !ext.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .filter(|exts: &Vec<String>| !exts.is_empty())
        .unwrap_or_else(|| vec![".COM".into(), ".EXE".into(), ".BAT".into(), ".CMD".into()]);
    let has_extension = given.extension().is_some();
    for folder in path.map(std::env::split_paths).into_iter().flatten() {
        let candidate = folder.join(given);
        if has_extension && candidate.is_file() {
            return candidate;
        }
        for ext in &extensions {
            let mut name = candidate.clone().into_os_string();
            name.push(ext);
            let with = PathBuf::from(name);
            if with.is_file() {
                return with;
            }
        }
    }
    given.to_path_buf()
}

/// Runs `command` (its program, arguments, folder and environment changes) under `policy` and
/// returns its exit code.
#[cfg(windows)]
pub fn run(command: &std::process::Command, policy: &Policy, dir: &Path) -> i32 {
    let project = &policy.project;
    let temp = temp_dir(dir, project);
    let _ = std::fs::create_dir_all(&temp);
    let system_temp = [crate::paths::resolve(&std::env::temp_dir())];
    let wanted = plan(policy, &temp, &system_temp);
    let mut record = Record::load(dir, project);
    if record.scheme != SCHEME {
        record = Record {
            scheme: SCHEME.to_owned(),
            grants: Vec::new(),
        };
    }
    let stale = stale(&record.grants, &wanted);
    for path in &stale {
        if let Err(error) = sys::revoke(path) {
            eprintln!(
                "Pistachio's sandbox: {} could not be closed again: {error}",
                path.display()
            );
        }
    }
    let mut granted = Vec::new();
    for grant in wanted {
        // Taking a label back resets those inside the folder, hidden paths' among them.
        // A hidden file loses its label when a program saves it by replacing it.
        let replaced = grant.access == Access::Deny && grant.path.is_file();
        let done = !replaced && stale.is_empty() && record.grants.contains(&grant);
        match if done { Ok(()) } else { sys::grant(&grant) } {
            Ok(()) => granted.push(grant),
            // A folder Windows keeps no labels for (a FAT drive) is open to everyone anyway.
            Err(error) if grant.access == Access::Deny => eprintln!(
                "Pistachio's sandbox: {} could not be hidden: {error}",
                grant.path.display()
            ),
            Err(_) => {}
        }
    }
    record.grants = granted;
    let _ = record.save(dir, project);

    let mut changes: Vec<(OsString, Option<OsString>)> = command
        .get_envs()
        .map(|(name, value)| (name.to_owned(), value.map(OsStr::to_owned)))
        .collect();
    for name in ["TEMP", "TMP", "TMPDIR"] {
        changes.push((name.into(), Some(temp.clone().into_os_string())));
    }
    let env = environment(std::env::vars_os(), changes);
    let lookup = |wanted: &str| {
        env.iter()
            .find(|(name, _)| name.to_string_lossy().eq_ignore_ascii_case(wanted))
            .map(|(_, value)| value.as_os_str())
    };
    let program = find_program(command.get_program(), lookup("PATH"), lookup("PATHEXT"));
    let args: Vec<OsString> = command.get_args().map(OsStr::to_owned).collect();
    let cwd = command
        .get_current_dir()
        .map_or_else(|| project.clone(), Path::to_path_buf);
    match sys::spawn_and_wait(&program, &args, &cwd, &env, false) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{}: {error}", program.display());
            127
        }
    }
}

/// Whether commands run here at low integrity: `cmd /c exit 7`, and Git Bash's `exit 7` where
/// it is installed (pi runs commands in it), from the Windows folder.
#[cfg(windows)]
pub fn works() -> Result<(), String> {
    let windows =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let env = environment(std::env::vars_os(), []);
    let mut tests = vec![(
        windows.join("System32").join("cmd.exe"),
        vec![OsString::from("/c"), OsString::from("exit 7")],
    )];
    let bash = std::env::var_os("ProgramFiles")
        .map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from)
        .join(r"Git\bin\bash.exe");
    if bash.is_file() {
        tests.push((bash, vec![OsString::from("-c"), OsString::from("exit 7")]));
    }
    for (program, args) in tests {
        let name = program
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        match sys::spawn_and_wait(&program, &args, &windows, &env, false) {
            Ok(7) => {}
            Ok(code) => {
                return Err(format!(
                    "a test command ({name}) in it ended with {code} instead of 7"
                ));
            }
            Err(error) => {
                return Err(format!(
                    "a test command ({name}) could not start in it: {error}"
                ));
            }
        }
    }
    Ok(())
}

/// The SID a restricted token's process is granted folders with (`RESTRICTED`).
pub const RESTRICTED_SID: &str = "S-1-5-12";

/// Runs `program` confined to `policy`'s writable folders, for a program of Pistachio's own
/// (the file server) rather than a user's command, and returns its exit code.
///
/// `strict`: a restricted token besides low integrity. Its process passes an access check only
/// if both its user and a few groups (Everyone, Users, Authenticated Users and `RESTRICTED`)
/// are allowed in: the home folder, which only the user, the system and administrators may
/// open, can't be read, while Windows' own files can. The writable folders are granted to
/// `RESTRICTED` and labelled low. Without `strict`, only low integrity: it can't change
/// anything else, but can read what the user may (see the module's notes).
#[cfg(windows)]
pub fn run_confined(
    policy: &Policy,
    program: &Path,
    args: &[OsString],
    extra_env: &[(&str, &str)],
    strict: bool,
) -> Result<i32, String> {
    let temp = policy.project.join("tmp");
    std::fs::create_dir_all(&temp).map_err(|error| format!("{}: {error}", temp.display()))?;
    let mut writable = policy.writable.clone();
    writable.push(temp.clone());
    for path in writable.iter().filter(|path| path.exists()) {
        sys::grant(&Grant {
            path: path.clone(),
            access: Access::Write,
        })
        .map_err(|error| format!("labelling {}: {error}", path.display()))?;
        if strict {
            grant_restricted(path)?;
        }
    }
    let mut changes: Vec<(OsString, Option<OsString>)> = extra_env
        .iter()
        .map(|(name, value)| (OsString::from(name), Some(OsString::from(value))))
        .collect();
    for name in ["TEMP", "TMP", "TMPDIR"] {
        changes.push((name.into(), Some(temp.clone().into_os_string())));
    }
    let env = environment(std::env::vars_os(), changes);
    sys::spawn_and_wait(program, args, &policy.project, &env, strict)
        .map_err(|error| format!("{}: {error}", program.display()))
}

/// Lets processes with a restricted token change `path` and what is in it.
#[cfg(windows)]
fn grant_restricted(path: &Path) -> Result<(), String> {
    let root =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let output = std::process::Command::new(root.join("System32").join("icacls.exe"))
        .arg(path)
        .args(["/grant", &format!("*{RESTRICTED_SID}:(OI)(CI)F"), "/Q"])
        .output()
        .map_err(|error| format!("icacls: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "granting {} to the restricted token: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[cfg(windows)]
// Win32 calls: each is given buffers of the size it asked for, freed after; counts and sizes are
// small (a few SIDs, handles and bytes), so the casts to Windows' integer types don't truncate.
#[allow(
    unsafe_code,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap
)]
mod sys {
    use std::ffi::{OsStr, OsString, c_void};
    use std::io;
    use std::os::windows::ffi::OsStrExt as _;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::GENERIC_ALL;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_SUCCESS, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, LocalFree,
        SetHandleInformation, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSidToSidW, ProgressInvokeNever, SE_FILE_OBJECT, SetNamedSecurityInfoW,
        TREE_SEC_INFO_RESET, TreeSetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACL, ACL_REVISION, AddAccessAllowedAce, AddMandatoryAce, CONTAINER_INHERIT_ACE,
        CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, GetLengthSid, GetTokenInformation,
        InitializeAcl, LABEL_SECURITY_INFORMATION, OBJECT_INHERIT_ACE, PSID, SID_AND_ATTRIBUTES,
        SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DEFAULT_DACL,
        TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER, TokenDefaultDacl,
        TokenIntegrityLevel, TokenUser,
    };
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
        GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
        LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcessToken, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
        TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    };

    use super::{Access, Grant};

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// The last Windows error, saying which call it came from.
    fn failed(call: &str) -> io::Error {
        let error = io::Error::last_os_error();
        io::Error::new(error.kind(), format!("{call}: {error}"))
    }

    /// A handle closed when dropped.
    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    /// Memory Windows allocated with `LocalAlloc`, freed when dropped.
    struct Local(*mut c_void);

    impl Drop for Local {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { LocalFree(self.0) };
            }
        }
    }

    /// A SID from its text (`S-1-…`).
    fn sid(text: &str) -> io::Result<Local> {
        let mut sid: PSID = null_mut();
        let text = wide(OsStr::new(text));
        if unsafe { ConvertStringSidToSidW(text.as_ptr(), &raw mut sid) } == 0 {
            return Err(failed("ConvertStringSidToSidW"));
        }
        Ok(Local(sid))
    }

    fn check(error: u32) -> io::Result<()> {
        if error == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(error as i32))
        }
    }

    /// Integrity levels: commands run at low, the user's programs at medium.
    const LOW: &str = "S-1-16-4096";
    const MEDIUM: &str = "S-1-16-8192";
    /// A label's policy: lower levels may not write, or read, the object.
    const NO_WRITE_UP: u32 = 0x1;
    const NO_READ_UP: u32 = 0x2;
    /// The attribute of a token's integrity level.
    const SE_GROUP_INTEGRITY: u32 = 0x20;

    /// Sets the integrity label of `path` (`None`: takes its own label away, so it has its
    /// folder's again, or medium). On a folder the label passes on to what is in it, and
    /// Windows passes it on to everything already there.
    fn label(path: &Path, level: Option<(&str, u32)>) -> io::Result<()> {
        let inherit = if path.is_dir() {
            OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE
        } else {
            0
        };
        let mut acl = mandatory_acl(level, inherit)?;
        let name = wide(path.as_os_str());
        check(unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                null(),
                acl.as_mut_ptr().cast(),
            )
        })
    }

    /// A label list (SACL) with `level`'s label, or none.
    fn mandatory_acl(level: Option<(&str, u32)>, inherit: u32) -> io::Result<Vec<u64>> {
        let level = level
            .map(|(text, policy)| sid(text).map(|sid| (sid, policy)))
            .transpose()?;
        let size = 8 + level
            .as_ref()
            .map_or(0, |(sid, _)| 8 + unsafe { GetLengthSid(sid.0) });
        let mut acl = vec![0u64; (size as usize).div_ceil(8)];
        let acl_ptr: *mut ACL = acl.as_mut_ptr().cast();
        if unsafe { InitializeAcl(acl_ptr, size, ACL_REVISION) } == 0 {
            return Err(failed("InitializeAcl"));
        }
        if let Some((sid, policy)) = &level
            && unsafe { AddMandatoryAce(acl_ptr, ACL_REVISION, inherit, *policy, sid.0) } == 0
        {
            return Err(failed("AddMandatoryAce"));
        }
        Ok(acl)
    }

    /// Opens `grant`'s path to commands: a folder they may change gets the low label, one they
    /// must not read (`Deny`) the medium label that low commands may neither read nor write.
    /// Reading needs nothing: low commands read what the user may.
    pub fn grant(grant: &Grant) -> io::Result<()> {
        match grant.access {
            Access::Read => Ok(()),
            Access::Write => label(&grant.path, Some((LOW, NO_WRITE_UP))),
            Access::Deny => label(&grant.path, Some((MEDIUM, NO_WRITE_UP | NO_READ_UP))),
        }
    }

    /// Takes back what was granted on `path`, and the labels of everything in it: what a
    /// command made there has a low label of its own, not one inherited from the folder.
    pub fn revoke(path: &Path) -> io::Result<()> {
        if !path.exists() {
            return Ok(());
        }
        let mut acl = mandatory_acl(None, 0)?;
        let name = wide(path.as_os_str());
        check(unsafe {
            TreeSetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                null(),
                acl.as_mut_ptr().cast(),
                TREE_SEC_INFO_RESET,
                None,
                ProgressInvokeNever,
                null(),
            )
        })
    }

    /// The user's token at low integrity, with its privileges dropped. Low integrity keeps
    /// commands from changing anything that isn't labelled low, whatever their groups allow, so
    /// the administrators group (deny-only already, unless Pistachio runs elevated) is left as
    /// it is: without it an elevated process's commands can't start (user32 fails to load,
    /// 0xC0000142). Not a restricted token (restricting SIDs) either: programs like Git Bash's
    /// (MSYS) then can't open what they make for themselves.
    fn low_token(restricted: bool) -> io::Result<Owned> {
        let mut own: HANDLE = null_mut();
        if unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
                &raw mut own,
            )
        } == 0
        {
            return Err(failed("OpenProcessToken"));
        }
        let own = Owned(own);
        // With `restricted`, only what these groups may open too: see `run_confined`.
        let groups = if restricted {
            [EVERYONE, USERS, AUTHENTICATED_USERS, RESTRICTED]
                .iter()
                .map(|text| sid(text))
                .collect::<io::Result<Vec<Local>>>()?
        } else {
            Vec::new()
        };
        let restricting: Vec<SID_AND_ATTRIBUTES> = groups
            .iter()
            .map(|sid| SID_AND_ATTRIBUTES {
                Sid: sid.0,
                Attributes: 0,
            })
            .collect();
        let mut token: HANDLE = null_mut();
        if unsafe {
            CreateRestrictedToken(
                own.0,
                DISABLE_MAX_PRIVILEGE,
                0,
                null(),
                0,
                null(),
                restricting.len() as u32,
                if restricting.is_empty() {
                    null()
                } else {
                    restricting.as_ptr()
                },
                &raw mut token,
            )
        } == 0
        {
            return Err(failed("CreateRestrictedToken"));
        }
        let token = Owned(token);
        if restricted {
            default_dacl(&own, &token)?;
        }
        let low = sid(LOW)?;
        let level = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: low.0,
                Attributes: SE_GROUP_INTEGRITY,
            },
        };
        if unsafe {
            SetTokenInformation(
                token.0,
                TokenIntegrityLevel,
                (&raw const level).cast(),
                size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(low.0),
            )
        } == 0
        {
            return Err(failed("SetTokenInformation"));
        }
        Ok(token)
    }

    const EVERYONE: &str = "S-1-1-0";
    const USERS: &str = "S-1-5-32-545";
    const AUTHENTICATED_USERS: &str = "S-1-5-11";
    const RESTRICTED: &str = super::RESTRICTED_SID;
    const SYSTEM: &str = "S-1-5-18";

    /// What a restricted token's process makes for itself (its threads, events, pipes) is open
    /// to the user, the system and `RESTRICTED`: else it couldn't open its own things, as the
    /// usual default only names the user.
    fn default_dacl(own: &Owned, token: &Owned) -> io::Result<()> {
        let mut size = 0u32;
        unsafe { GetTokenInformation(own.0, TokenUser, null_mut(), 0, &raw mut size) };
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        if unsafe {
            GetTokenInformation(
                own.0,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                size,
                &raw mut size,
            )
        } == 0
        {
            return Err(failed("GetTokenInformation"));
        }
        let user: *const TOKEN_USER = buffer.as_ptr().cast();
        let user_sid = unsafe { (*user).User.Sid };
        let (system, restricted) = (sid(SYSTEM)?, sid(RESTRICTED)?);
        let sids = [user_sid, system.0, restricted.0];
        let size = 8 + sids
            .iter()
            .map(|sid| 8 + unsafe { GetLengthSid(*sid) })
            .sum::<u32>();
        let mut acl = vec![0u64; (size as usize).div_ceil(8)];
        let acl_ptr: *mut ACL = acl.as_mut_ptr().cast();
        if unsafe { InitializeAcl(acl_ptr, size, ACL_REVISION) } == 0 {
            return Err(failed("InitializeAcl"));
        }
        for sid in sids {
            if unsafe { AddAccessAllowedAce(acl_ptr, ACL_REVISION, GENERIC_ALL, sid) } == 0 {
                return Err(failed("AddAccessAllowedAce"));
            }
        }
        let dacl = TOKEN_DEFAULT_DACL {
            DefaultDacl: acl_ptr,
        };
        if unsafe {
            SetTokenInformation(
                token.0,
                TokenDefaultDacl,
                (&raw const dacl).cast(),
                size_of::<TOKEN_DEFAULT_DACL>() as u32,
            )
        } == 0
        {
            return Err(failed("SetTokenInformation (default DACL)"));
        }
        Ok(())
    }

    /// The environment block: `NAME=value\0…\0\0` in UTF-16.
    fn environment_block(env: &[(OsString, OsString)]) -> Vec<u16> {
        let mut block = Vec::new();
        for (name, value) in env {
            block.extend(name.encode_wide());
            block.push(u16::from(b'='));
            block.extend(value.encode_wide());
            block.push(0);
        }
        if block.is_empty() {
            block.push(0);
        }
        block.push(0);
        block
    }

    /// Starts `program` with the low token, in a job that ends it and everything it
    /// starts when this process ends, with this process's standard input and output, and waits
    /// for it.
    pub fn spawn_and_wait(
        program: &Path,
        args: &[OsString],
        cwd: &Path,
        env: &[(OsString, OsString)],
        restricted: bool,
    ) -> io::Result<i32> {
        let token = low_token(restricted)?;

        let job = Owned(unsafe { CreateJobObjectW(null(), null()) });
        if job.0.is_null() {
            return Err(failed("CreateJobObjectW"));
        }
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        } == 0
        {
            return Err(failed("SetInformationJobObject"));
        }

        // Only the standard handles are passed on.
        let std_handles: Vec<HANDLE> = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
            .into_iter()
            .map(|which| unsafe { GetStdHandle(which) })
            .collect();
        let mut inherit: Vec<HANDLE> = Vec::new();
        for &handle in &std_handles {
            if handle.is_null() || handle == INVALID_HANDLE_VALUE || inherit.contains(&handle) {
                continue;
            }
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) }
                != 0
            {
                inherit.push(handle);
            }
        }

        let mut size = 0usize;
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut size) };
        let mut attributes = vec![0u64; size.div_ceil(8)];
        let list: LPPROC_THREAD_ATTRIBUTE_LIST = attributes.as_mut_ptr().cast();
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &raw mut size) } == 0 {
            return Err(failed("InitializeProcThreadAttributeList"));
        }
        struct List(LPPROC_THREAD_ATTRIBUTE_LIST);
        impl Drop for List {
            fn drop(&mut self) {
                unsafe { DeleteProcThreadAttributeList(self.0) };
            }
        }
        let _list = List(list);
        if !inherit.is_empty()
            && unsafe {
                UpdateProcThreadAttribute(
                    list,
                    0,
                    PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                    inherit.as_ptr().cast(),
                    inherit.len() * size_of::<HANDLE>(),
                    null_mut(),
                    null(),
                )
            } == 0
        {
            return Err(failed("UpdateProcThreadAttribute"));
        }

        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = std_handles[0];
        startup.StartupInfo.hStdOutput = std_handles[1];
        startup.StartupInfo.hStdError = std_handles[2];
        startup.lpAttributeList = list;

        let mut line = wide(OsStr::new(&super::command_line(program.as_os_str(), args)));
        let application = wide(program.as_os_str());
        let directory = wide(cwd.as_os_str());
        let block = environment_block(env);
        let mut process: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let mut start = |extended: bool| {
            let flags = CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED | CREATE_NO_WINDOW;
            startup.StartupInfo.cb = if extended {
                size_of::<STARTUPINFOEXW>()
            } else {
                size_of::<STARTUPINFOW>()
            } as u32;
            unsafe {
                CreateProcessAsUserW(
                    token.0,
                    application.as_ptr(),
                    line.as_mut_ptr(),
                    null(),
                    null(),
                    i32::from(!inherit.is_empty()),
                    if extended {
                        flags | EXTENDED_STARTUPINFO_PRESENT
                    } else {
                        flags
                    },
                    block.as_ptr().cast(),
                    directory.as_ptr(),
                    &raw const startup.StartupInfo,
                    &raw mut process,
                )
            }
        };
        if start(true) == 0 {
            let error = failed("CreateProcessAsUserW");
            // Some standard handles (a console's, say) can't be in a list of handles to pass
            // on: then it inherits what this process lets inherit, which is little, as this
            // helper starts with only its standard handles.
            if error.raw_os_error() != Some(87) || inherit.is_empty() {
                return Err(error);
            }
            eprintln!("pistachio sandbox: {error}; starting it without a handle list");
            if start(false) == 0 {
                return Err(failed("CreateProcessAsUserW (without a handle list)"));
            }
        }
        let child = Owned(process.hProcess);
        let thread = Owned(process.hThread);
        if unsafe { AssignProcessToJobObject(job.0, child.0) } == 0 {
            let error = failed("AssignProcessToJobObject");
            unsafe { TerminateProcess(child.0, 1) };
            return Err(error);
        }
        unsafe { ResumeThread(thread.0) };
        drop(thread);
        if unsafe { WaitForSingleObject(child.0, INFINITE) } != WAIT_OBJECT_0 {
            return Err(failed("WaitForSingleObject"));
        }
        let mut code = 0u32;
        if unsafe { GetExitCodeProcess(child.0, &raw mut code) } == 0 {
            return Err(failed("GetExitCodeProcess"));
        }
        Ok(code as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Network;

    fn policy(project: &Path) -> Policy {
        Policy {
            project: project.to_path_buf(),
            private: Vec::new(),
            readable: Vec::new(),
            writable: vec![project.to_path_buf()],
            hidden: Vec::new(),
            network: Network::On,
            proxy: None,
        }
    }

    #[test]
    fn the_plan_opens_what_exists_and_denies_hidden_paths() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        let (project, temp, system_temp, home) = (
            root.join("project"),
            root.join("own-temp"),
            root.join("system-temp"),
            root.join("home"),
        );
        for folder in [&project, &temp, &system_temp, &home.join(".ssh")] {
            std::fs::create_dir_all(folder).expect("mkdir");
        }
        let mut policy = policy(&project);
        policy.writable.push(system_temp.clone());
        policy.writable.push(root.join("not-there"));
        policy.readable.push(home.clone());
        policy.hidden.push(home.join(".ssh"));
        policy.hidden.push(root.join("elsewhere/.aws"));
        let grants = plan(&policy, &temp, std::slice::from_ref(&system_temp));
        assert_eq!(
            grants,
            vec![
                Grant {
                    path: temp,
                    access: Access::Write
                },
                Grant {
                    path: project,
                    access: Access::Write
                },
                Grant {
                    path: home.clone(),
                    access: Access::Read
                },
                Grant {
                    path: home.join(".ssh"),
                    access: Access::Deny
                },
            ]
        );
    }

    #[test]
    fn what_is_no_longer_wanted_is_taken_back() {
        let grant = |path: &str| Grant {
            path: PathBuf::from(path),
            access: Access::Read,
        };
        assert_eq!(
            stale(
                &[grant(r"C:\a"), grant(r"C:\b")],
                &[grant(r"c:\A"), grant(r"C:\c")]
            ),
            vec![PathBuf::from(r"C:\b")]
        );
        let write = Grant {
            access: Access::Write,
            ..grant(r"C:\a")
        };
        assert_eq!(
            stale(&[write], &[grant(r"C:\a")]),
            vec![PathBuf::from(r"C:\a")],
            "no longer writable"
        );
    }

    #[test]
    fn arguments_are_quoted_the_way_programs_split_them() {
        let line = command_line(
            OsStr::new(r"C:\Program Files\Git\bin\bash.exe"),
            &[
                "-c".into(),
                r#"echo "hi" && ls C:\dir\"#.into(),
                String::new().into(),
                r"plain\path".into(),
            ],
        );
        assert_eq!(
            line,
            r#""C:\Program Files\Git\bin\bash.exe" -c "echo \"hi\" && ls C:\dir\\" "" plain\path"#
        );
    }

    #[test]
    fn the_environment_changes_without_case_and_is_sorted() {
        let env = environment(
            [
                ("Path".into(), "a".into()),
                ("TEMP".into(), "old".into()),
                ("SECRET".into(), "x".into()),
            ],
            [
                ("PATH".into(), Some("b".into())),
                ("secret".into(), None),
                ("temp".into(), Some("new".into())),
            ],
        );
        assert_eq!(
            env,
            vec![
                (OsString::from("PATH"), OsString::from("b")),
                (OsString::from("temp"), OsString::from("new")),
            ]
        );
    }

    #[test]
    fn programs_are_found_on_the_path_with_their_extension() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("tool.EXE"), "").expect("write");
        let found = find_program(
            OsStr::new("tool"),
            Some(dir.path().as_os_str()),
            Some(OsStr::new(".COM;.EXE")),
        );
        assert_eq!(found, dir.path().join("tool.EXE"));
        assert_eq!(
            find_program(OsStr::new("missing"), Some(dir.path().as_os_str()), None),
            PathBuf::from("missing")
        );
    }
}
