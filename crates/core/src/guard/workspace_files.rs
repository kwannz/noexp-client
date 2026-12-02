//! Handle-relative access for the editor and the three model text-file tools.
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, Metadata, OpenOptions},
};
use kernel::{
    sha256_hex, AppError, AppResult, ErrorClass, WorkspaceEntryOp, WorkspaceProvisionStep,
};

use crate::guard::workspace_sandbox::check_sensitive_path;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFileEntry {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    #[ts(type = "number")]
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub git_status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFileContent {
    pub rel_path: String,
    pub content: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub is_binary: bool,
    pub truncated: bool,
    pub revision: Option<String>,
}

pub const MAX_WORKSPACE_READ_BYTES: u64 = 5 * 1024 * 1024;

pub fn text_path(path: &Path) -> AppResult<&str> {
    path.to_str().ok_or_else(|| {
        AppError::InvalidInput(format!(
            "Path cannot be represented as UTF-8: {}",
            path.display()
        ))
    })
}

pub fn protected(path: &Path) -> Option<String> {
    protected_location(path, false)
}

fn protected_location(path: &Path, managed_worktree: bool) -> Option<String> {
    for ancestor in path.ancestors() {
        if let Some(reason) = check_sensitive_path(ancestor, false) {
            return Some(reason);
        }
        if let Some(name) = ancestor.file_name().and_then(OsStr::to_str) {
            if name.eq_ignore_ascii_case(".git")
                || (!managed_worktree && name.eq_ignore_ascii_case(".worktrees"))
            {
                return Some(format!(
                    "Git metadata is managed by the workspace: {}",
                    path.display()
                ));
            }
        }
    }
    None
}

fn guard_path(path: &Path) -> AppResult<()> {
    match protected(path) {
        Some(reason) => Err(AppError::coded("GRD-031", ErrorClass::UserFixable, reason)),
        None => Ok(()),
    }
}

/// Open each canonical component relative to its parent handle. A component replaced by a link
/// after binding must fail before any file is read or written.
fn open_root(path: &Path, create_missing: bool) -> AppResult<Dir> {
    // Older macOS bindings may use Darwin's system /tmp, /var or /etc alias.
    // Expand the trusted system prefix only. A new link at any user-controlled
    // project component must never change the bound directory.
    #[cfg(target_os = "macos")]
    let legacy_path = ["tmp", "var", "etc"].into_iter().find_map(|name| {
        match path.strip_prefix(Path::new("/").join(name)) {
            Ok(tail) => Some(Path::new("/private").join(name).join(tail)),
            Err(_) => None,
        }
    });
    #[cfg(target_os = "macos")]
    let path = legacy_path.as_deref().map_or(path, |resolved| resolved);

    let anchor = path
        .ancestors()
        .last()
        .filter(|base| base.is_absolute())
        .ok_or_else(|| AppError::InvalidInput("Bound workspace needs an absolute root".into()))?;
    let dir = Dir::open_ambient_dir(anchor, ambient_authority())?;
    let relative = path
        .strip_prefix(anchor)
        .map_err(|err| AppError::InvalidInput(err.to_string()))?;
    descend(dir, relative, create_missing)
}

fn descend(mut dir: Dir, path: &Path, create_missing: bool) -> AppResult<Dir> {
    for component in path.components() {
        match component {
            Component::Normal(name) => {
                dir = match dir.open_dir_nofollow(name) {
                    Ok(child) => child,
                    Err(err) if create_missing && err.kind() == io::ErrorKind::NotFound => {
                        match dir.create_dir(name) {
                            Ok(()) => {}
                            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                            Err(err) => return Err(err.into()),
                        }
                        dir.open_dir_nofollow(name)?
                    }
                    Err(err) => return Err(err.into()),
                };
            }
            Component::Prefix(_)
            | Component::RootDir
            | Component::CurDir
            | Component::ParentDir => {
                return Err(AppError::coded(
                    "GRD-030",
                    ErrorClass::UserFixable,
                    "Expected a workspace-relative path",
                ))
            }
        }
    }
    Ok(dir)
}

fn conflict() -> AppError {
    AppError::coded(
        "WKS-032",
        ErrorClass::UserFixable,
        "The file changed or the destination already exists. Reload it before saving.",
    )
}

pub(crate) fn relative(raw: &str, allow_root: bool) -> AppResult<PathBuf> {
    if allow_root && (raw.is_empty() || raw == ".") {
        return Ok(PathBuf::new());
    }
    let path = Path::new(raw);
    if raw.is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(AppError::coded(
            "GRD-030",
            ErrorClass::UserFixable,
            "A path must be relative to its workspace and contain no parent components",
        ));
    }
    #[cfg(windows)]
    for part in path.components() {
        let name = text_path(Path::new(part.as_os_str()))?;
        let stem = name
            .split('.')
            .next()
            .map_or("", str::trim_end)
            .to_ascii_uppercase();
        if name.contains(':')
            || name.ends_with(['.', ' '])
            || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$")
            || ["COM", "LPT"].iter().any(|p| {
                stem.strip_prefix(p)
                    .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit())
            })
        {
            return Err(AppError::InvalidInput(
                "A filename contains a reserved Windows name".into(),
            ));
        }
    }
    guard_path(path)?;
    Ok(path.to_owned())
}

fn display_name(path: &Path) -> AppResult<String> {
    path.components()
        .map(|p| text_path(Path::new(p.as_os_str())))
        .collect::<AppResult<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

/// A path into the committed snapshot passes the same relative-path and protection checks as
/// the working-tree editor and is returned with `/` separators for Git.
pub fn snapshot_path(raw: &str, allow_root: bool) -> AppResult<String> {
    display_name(&relative(raw, allow_root)?)
}

/// One rule turns read bytes into editor content: `None` or more than the read limit is
/// truncated, NUL or invalid UTF-8 is binary, and text carries its content hash as revision.
pub fn text_content(rel_path: String, size_bytes: u64, bytes: Option<Vec<u8>>) -> WorkspaceFileContent {
    let mut result = WorkspaceFileContent {
        rel_path,
        content: String::new(),
        size_bytes,
        is_binary: false,
        truncated: true,
        revision: None,
    };
    let Some(bytes) = bytes else { return result };
    result.size_bytes = bytes.len() as u64;
    result.truncated = result.size_bytes > MAX_WORKSPACE_READ_BYTES;
    if result.truncated {
        return result;
    }
    if bytes.contains(&0) {
        result.is_binary = true;
    } else {
        match String::from_utf8(bytes) {
            Ok(text) => {
                result.revision = Some(sha256_hex(text.as_bytes()));
                result.content = text;
            }
            Err(_) => result.is_binary = true,
        }
    }
    result
}

fn parent<'a>(root: &Dir, path: &'a Path, create_missing: bool) -> AppResult<(Dir, &'a OsStr)> {
    let name = path
        .file_name()
        .ok_or_else(|| AppError::InvalidInput("A named workspace entry is required".into()))?;
    let dir = path
        .parent()
        .ok_or_else(|| AppError::InvalidInput("Missing workspace parent".into()))?;
    Ok((descend(root.try_clone()?, dir, create_missing)?, name))
}

fn existing(dir: &Dir, name: &OsStr) -> AppResult<Option<Metadata>> {
    match dir.symlink_metadata(name) {
        Ok(meta) if meta.is_file() || meta.is_dir() => Ok(Some(meta)),
        Ok(_) => Err(AppError::coded(
            "GRD-030",
            ErrorClass::UserFixable,
            "Links and special files are unavailable in the workspace editor",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn read_text(
    dir: &Dir,
    name: &OsStr,
    label: String,
) -> AppResult<(WorkspaceFileContent, cap_std::fs::Permissions)> {
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = dir.open_with(name, &options)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(AppError::coded(
            "GRD-030",
            ErrorClass::UserFixable,
            "Only regular files with a single directory entry can be opened",
        ));
    }
    let bytes = if meta.len() > MAX_WORKSPACE_READ_BYTES {
        None
    } else {
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(MAX_WORKSPACE_READ_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Some(bytes)
    };
    Ok((text_content(label, meta.len(), bytes), meta.permissions()))
}

enum ExpectedFile<'a> {
    Create,
    Revision(&'a str),
    Approved,
}

pub struct WorkspaceTextFile {
    root: Dir,
    path: PathBuf,
}

impl WorkspaceTextFile {
    fn new(root: Dir, raw: &str) -> AppResult<Self> {
        Ok(Self {
            root,
            path: relative(raw, false)?,
        })
    }

    /// Model callers also accept an absolute path inside the bound workspace.
    pub fn for_model(root: &Path, target: &Path) -> AppResult<Self> {
        let dir = WorkspaceDirectory::open(root, true)?;
        let relative = if target.is_absolute() {
            match target.strip_prefix(root) {
                Ok(path) => path.to_owned(),
                Err(_) => {
                    let canonical = std::fs::canonicalize(root)?;
                    target
                        .strip_prefix(&canonical)
                        .map_err(|_| {
                            AppError::coded(
                                "GRD-030",
                                ErrorClass::UserFixable,
                                "File is outside the bound workspace",
                            )
                        })?
                        .to_owned()
                }
            }
        } else {
            target.to_owned()
        };
        dir.file(text_path(&relative)?)
    }

    pub fn read(&self) -> AppResult<WorkspaceFileContent> {
        let (dir, name) = parent(&self.root, &self.path, false)?;
        read_text(&dir, name, display_name(&self.path)?).map(|(file, _)| file)
    }

    pub fn read_editable(&self) -> AppResult<(String, String)> {
        let file = self.read()?;
        match file.revision {
            Some(revision) => Ok((file.content, revision)),
            None if file.truncated => Err(AppError::coded(
                "WKS-011",
                ErrorClass::UserFixable,
                format!("File '{}' exceeds the 5 MiB workspace limit", file.rel_path),
            )),
            None => Err(AppError::InvalidInput(format!(
                "File '{}' contains binary data",
                file.rel_path
            ))),
        }
    }

    pub fn save(&self, content: String, revision: Option<&str>) -> AppResult<WorkspaceFileContent> {
        let expected = match revision {
            Some(hash) => ExpectedFile::Revision(hash),
            None => ExpectedFile::Create,
        };
        self.write(content, expected)
    }

    pub fn save_approved(&self, content: String) -> AppResult<WorkspaceFileContent> {
        self.write(content, ExpectedFile::Approved)
    }

    fn write(
        &self,
        content: String,
        expected: ExpectedFile<'_>,
    ) -> AppResult<WorkspaceFileContent> {
        let root = &self.root;
        let path = &self.path;
        if content.len() as u64 > MAX_WORKSPACE_READ_BYTES || content.as_bytes().contains(&0) {
            return Err(AppError::InvalidInput(
                "Only UTF-8 text of at most 5 MiB can be saved".into(),
            ));
        }
        let (dir, name) = parent(root, path, matches!(&expected, ExpectedFile::Approved))?;
        let label = display_name(path)?;
        let mut staged = cap_tempfile::TempFile::new(&dir)?;
        #[cfg(unix)]
        {
            use cap_std::fs::PermissionsExt;
            staged
                .as_file()
                .set_permissions(cap_std::fs::Permissions::from_mode(0o600))?;
        }
        staged.as_file_mut().write_all(content.as_bytes())?;
        let previous = existing(&dir, name)?;
        match (previous, expected) {
            (Some(meta), requirement @ (ExpectedFile::Revision(_) | ExpectedFile::Approved)) => {
                if !meta.is_file() {
                    return Err(AppError::InvalidInput(format!(
                        "Not a regular workspace file: {label}"
                    )));
                }
                let (old, permissions) = read_text(&dir, name, label.clone())?;
                let Some(actual) = old.revision.as_deref() else {
                    return Err(AppError::InvalidInput(format!(
                        "File is binary or exceeds the 5 MiB limit: {label}"
                    )));
                };
                if let ExpectedFile::Revision(expected) = requirement {
                    if actual != expected {
                        return Err(conflict());
                    }
                }
                staged.as_file().set_permissions(permissions)?;
                staged.as_file().sync_all()?;
                staged.replace(name)?;
            }
            (None, ExpectedFile::Create | ExpectedFile::Approved) => {
                // Publish a completed file without overwriting a destination another writer just created.
                let unique = format!(".noexp-save-{}", uuid::Uuid::new_v4());
                staged.as_file().sync_all()?;
                staged.replace(OsStr::new(&unique))?;
                if let Err(err) = rename_new(&dir, OsStr::new(&unique), &dir, name) {
                    dir.remove_file(&unique)?;
                    if err.kind() == io::ErrorKind::AlreadyExists {
                        return Err(conflict());
                    }
                    return Err(err.into());
                }
            }
            (Some(_), ExpectedFile::Create) | (None, ExpectedFile::Revision(_)) => {
                return Err(conflict())
            }
        }
        Ok(WorkspaceFileContent {
            rel_path: label,
            size_bytes: content.len() as u64,
            revision: Some(sha256_hex(content.as_bytes())),
            content,
            is_binary: false,
            truncated: false,
        })
    }
}

/// Rename an entry without replacing a destination created by a racing editor.
#[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
fn rename_new(dir: &Dir, source: &OsStr, new_dir: &Dir, destination: &OsStr) -> io::Result<()> {
    rustix::fs::renameat_with(
        dir,
        source,
        new_dir,
        destination,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(io::Error::from)
}

#[cfg(windows)]
fn rename_new(dir: &Dir, source: &OsStr, new_dir: &Dir, destination: &OsStr) -> io::Result<()> {
    use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, MoveFileExW};

    // cap-std opens directory handles without FILE_SHARE_DELETE on Windows. These parent paths
    // stay bound while MoveFileExW performs the no-replace move.
    fn child_path(dir: &Dir, name: &OsStr) -> io::Result<Vec<u16>> {
        let handle = dir.as_raw_handle();
        let needed = unsafe { GetFinalPathNameByHandleW(handle, std::ptr::null_mut(), 0, 0) };
        if needed == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut path = vec![0; needed as usize];
        let written = unsafe { GetFinalPathNameByHandleW(handle, path.as_mut_ptr(), needed, 0) };
        if written == 0 || written >= needed {
            return Err(io::Error::last_os_error());
        }
        path.truncate(written as usize);
        if path.last() != Some(&(b'\\' as u16)) {
            path.push(b'\\' as u16);
        }
        path.extend(name.encode_wide());
        path.push(0);
        Ok(path)
    }
    let from = child_path(dir, source)?;
    let to = child_path(new_dir, destination)?;
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(
    target_vendor = "apple",
    target_os = "linux",
    target_os = "android",
    windows
)))]
fn rename_new(_: &Dir, _: &OsStr, _: &Dir, _: &OsStr) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "This platform does not provide atomic no-replace rename",
    ))
}

fn occupied_reservation(path: &Path) -> AppError {
    AppError::coded("WKS-035", ErrorClass::UserFixable,
        format!("The reserved workspace is occupied or its creation receipt changed: {}", path.display()))
}

fn reservation_dir(parent: &Dir, name: &OsStr, path: &Path) -> AppResult<Option<Dir>> {
    match parent.symlink_metadata(name) {
        Ok(meta) if meta.is_dir() => Ok(Some(parent.open_dir_nofollow(name)?)),
        Ok(_) => Err(occupied_reservation(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn has_workspace_receipt(dir: &Dir, receipt: &OsStr, path: &Path) -> AppResult<bool> {
    let Some(marker) = reservation_dir(dir, receipt, path)? else { return Ok(false); };
    if marker.entries()?.next().transpose()?.is_some() {
        return Err(occupied_reservation(path));
    }
    Ok(true)
}

/// While a reservation is unpublished, only its empty nonce-named receipt may exist.
fn inspect_unpublished(dir: &Dir, receipt: &OsStr, path: &Path) -> AppResult<bool> {
    for entry in dir.entries()? {
        if entry?.file_name() != receipt {
            return Err(occupied_reservation(path));
        }
    }
    has_workspace_receipt(dir, receipt, path)
}

/// Stage a marked directory beside its destination and publish it without replacement.
/// The committed SQLite nonce authorizes exactly one temporary receipt across restarts.
pub fn create_reserved_directory(raw: &str, step: WorkspaceProvisionStep) -> AppResult<()> {
    let path = Path::new(raw);
    guard_path(path)?;
    let parent = path.parent().ok_or_else(|| AppError::InvalidInput("Missing workspace parent".into()))?;
    let name = path.file_name().ok_or_else(|| AppError::InvalidInput("Missing workspace name".into()))?;
    let parent = open_root(parent, matches!(step, WorkspaceProvisionStep::Publish(_)))?;
    let token = match step {
        WorkspaceProvisionStep::Publish(token) | WorkspaceProvisionStep::RemoveReceipt(token) | WorkspaceProvisionStep::Discard(token) => uuid::Uuid::from_bytes(token),
    };
    let receipt_name = format!(".noexp-receipt-{}", token.simple());
    let receipt = OsStr::new(&receipt_name);
    let stage_name = format!(".noexp-stage-{}", token.simple());
    let stage = OsStr::new(&stage_name);
    if matches!(step, WorkspaceProvisionStep::Discard(_)) {
        for entry in [name, stage] {
            match parent.symlink_metadata(entry) {
                Ok(meta) if !meta.is_dir() => continue,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
                Ok(_) => {}
            }
            let dir = parent.open_dir_nofollow(entry)?;
            if has_workspace_receipt(&dir, receipt, path)? {
                dir.remove_dir(receipt)?;
            }
            if entry == stage {
                // Unrecognized contents belong to the user. Never recursively remove stage
                // directories. The final workspace directory itself always stays in place.
                if dir.entries()?.next().transpose()?.is_none() {
                    drop(dir);
                    parent.remove_dir(stage)?;
                }
            }
        }
        return Ok(());
    }
    let leaf = match reservation_dir(&parent, name, path)? {
        Some(leaf) => leaf,
        None if matches!(step, WorkspaceProvisionStep::Publish(_)) => {
            // Its unguessable name is part of this reservation. A stopped process can
            // resume staging after mkdir, before the receipt, or just before rename.
            match parent.create_dir(stage) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
            let staged = reservation_dir(&parent, stage, path)?.ok_or_else(|| occupied_reservation(path))?;
            if !inspect_unpublished(&staged, receipt, path)? {
                staged.create_dir(receipt)?;
            }
            // On Windows an open child handle prevents rename; the parent stays pinned.
            drop(staged);
            let moved = rename_new(&parent, stage, &parent, name);
            match reservation_dir(&parent, name, path)? {
                Some(published) => published,
                None => {
                    moved?;
                    return Err(occupied_reservation(path));
                }
            }
        }
        None => return Err(occupied_reservation(path)),
    };
    if matches!(step, WorkspaceProvisionStep::Publish(_)) {
        if !inspect_unpublished(&leaf, receipt, path)? {
            return Err(occupied_reservation(path));
        }
    } else if has_workspace_receipt(&leaf, receipt, path)? {
        // Publication is committed. A crash after removal needs only the SQLite update.
        leaf.remove_dir(receipt)?;
    }
    Ok(())
}

/// Resolve the OS Documents location once, including a redirected existing ancestor.
pub(crate) fn managed_documents_destination(documents: &Path) -> AppResult<PathBuf> {
    for ancestor in documents.ancestors() {
        match dunce::canonicalize(ancestor) {
            Ok(existing) => {
                let tail = documents.strip_prefix(ancestor).map_err(|err| AppError::InvalidInput(err.to_string()))?;
                let root = existing.join(tail);
                guard_path(&root)?;
                return Ok(root);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
    }
    Err(AppError::InvalidInput(format!("Cannot resolve the Documents location: {}", documents.display())))
}

pub fn bindable_directory(raw: &str) -> AppResult<String> {
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err(AppError::InvalidInput(
            "A local folder must use an absolute path".into(),
        ));
    }
    guard_path(path)?;
    let canonical = dunce::canonicalize(path)?;
    guard_path(&canonical)?;
    if !fs::metadata(&canonical)?.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "Workspace is not a directory: {}",
            path.display()
        )));
    }
    Ok(text_path(&canonical)?.to_owned())
}

/// An opened workspace directory keeps file operations bound to the root selected by the user.
pub struct WorkspaceDirectory {
    root: PathBuf,
    directory: Dir,
}

impl WorkspaceDirectory {
    pub fn open(path: &Path, managed_worktree: bool) -> AppResult<Self> {
        if let Some(reason) = protected_location(path, managed_worktree) {
            return Err(AppError::coded("GRD-031", ErrorClass::UserFixable, reason));
        }
        let directory = open_root(path, false).map_err(|err| {
            AppError::coded(
                "WKS-033",
                ErrorClass::UserFixable,
                format!("Cannot reopen the bound workspace. Select the folder again: {err}"),
            )
        })?;
        Ok(Self {
            root: path.to_owned(),
            directory,
        })
    }

    pub fn into_std_file(self) -> std::fs::File {
        self.directory.into_std_file()
    }

    pub fn file(self, path: &str) -> AppResult<WorkspaceTextFile> {
        WorkspaceTextFile::new(self.directory, path)
    }

    /// Optional search and instruction inputs exclude missing, linked, binary and oversized files.
    pub fn discover_text(&self, raw: &Path) -> AppResult<Option<String>> {
        let path = relative(text_path(raw)?, false)?;
        match self.directory.symlink_metadata(&path) {
            Ok(meta) if !meta.is_file() => return Ok(None),
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        }
        let (dir, name) = parent(&self.directory, &path, false)?;
        match read_text(&dir, name, display_name(&path)?) {
            Ok((file, _)) => Ok(file.revision.map(|_| file.content)),
            Err(err) if err.code() == "GRD-030" => Ok(None),
            Err(err) => Err(err),
        }
    }

    pub fn folder_names(&self) -> AppResult<Vec<String>> {
        let mut children = Vec::new();
        for entry in self.directory.entries()? {
            let entry = entry?;
            let name = entry.file_name();
            if entry.file_type()?.is_dir() && protected(&self.root.join(&name)).is_none() {
                children.push(text_path(Path::new(&name))?.to_owned());
            }
        }
        Ok(children)
    }

    pub fn entries(
        self,
        raw: Option<&str>,
        changed: &[String],
    ) -> AppResult<Vec<WorkspaceFileEntry>> {
        let path = relative(raw.map_or("", |s| s), true)?;
        let dir = descend(self.directory, &path, false)?;
        let mut files = Vec::new();
        for result in dir.entries()? {
            let entry = result?;
            let name = entry.file_name();
            let rel = path.join(&name);
            if protected(&rel).is_some() {
                continue;
            }
            let meta = dir.symlink_metadata(&name)?;
            if !meta.is_file() && !meta.is_dir() {
                continue;
            }
            let label = display_name(&rel)?;
            let dirty = changed.iter().any(|p| Path::new(p).starts_with(&rel));
            files.push(WorkspaceFileEntry {
                name: text_path(Path::new(&name))?.to_owned(),
                rel_path: label,
                is_dir: meta.is_dir(),
                size_bytes: meta.len(),
                git_status: dirty.then(|| "changed".to_owned()),
            });
        }
        files.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
        Ok(files)
    }
    pub fn mutate(
        self,
        op: WorkspaceEntryOp,
        raw: &str,
        target: Option<&str>,
        recursive: bool,
    ) -> AppResult<bool> {
        let path = relative(raw, false)?;
        mutate(&self.directory, op, &path, target, recursive)
    }
}

struct TreeEntry {
    path: PathBuf,
    is_dir: bool,
}

/// Capture an allowed tree before mutating it. Deletion acts only on captured entries and
/// removes each directory only when actually empty.
fn tree(root: &Dir, start: &Path) -> AppResult<Vec<TreeEntry>> {
    let mut pending = vec![start.to_owned()];
    let mut entries = Vec::new();
    while let Some(path) = pending.pop() {
        guard_path(&path)?;
        let (dir, name) = parent(root, &path, false)?;
        let meta =
            existing(&dir, name)?.ok_or_else(|| AppError::NotFound(path.display().to_string()))?;
        if meta.is_dir() {
            for entry in descend(dir, Path::new(name), false)?.entries()? {
                pending.push(path.join(entry?.file_name()));
            }
        }
        entries.push(TreeEntry {
            path,
            is_dir: meta.is_dir(),
        });
    }
    Ok(entries)
}

fn mutate(
    root: &Dir,
    op: WorkspaceEntryOp,
    path: &Path,
    target: Option<&str>,
    recursive: bool,
) -> AppResult<bool> {
    let (dir, name) = parent(root, path, false)?;
    match op {
        WorkspaceEntryOp::CreateFile => {
            dir.open_with(name, OpenOptions::new().write(true).create_new(true))?;
        }
        WorkspaceEntryOp::CreateDir => dir.create_dir(name)?,
        WorkspaceEntryOp::Rename => {
            let target = relative(
                target.ok_or_else(|| {
                    AppError::InvalidInput("A rename destination is required".into())
                })?,
                false,
            )?;
            let (new_dir, new_name) = parent(root, &target, false)?;
            if existing(&new_dir, new_name)?.is_some() {
                return Err(conflict());
            }
            if target.starts_with(path) {
                return Err(AppError::InvalidInput(
                    "A directory cannot be moved into itself".into(),
                ));
            }
            tree(root, path)?;
            rename_new(&dir, name, &new_dir, new_name)?;
        }
        WorkspaceEntryOp::Delete => {
            let entries = tree(root, path)?;
            if !recursive && entries.len() > 1 {
                return Err(AppError::coded(
                    "WKS-030",
                    ErrorClass::UserFixable,
                    "Confirm recursive deletion of this non-empty directory",
                ));
            }
            for entry in entries.into_iter().rev() {
                let (directory, leaf) = parent(root, &entry.path, false)?;
                if entry.is_dir {
                    directory.remove_dir(leaf)?;
                } else {
                    directory.remove_file(leaf)?;
                }
            }
        }
    }
    Ok(true)
}
