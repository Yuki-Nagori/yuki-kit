//! Clang 编译数据库的通用解析与序列化。

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::tools::Staging;

/// `compile_commands.json` 中的一条编译命令。
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct CompileCommand {
    /// 调用编译器时使用的工作目录。
    pub directory: PathBuf,
    /// 源文件路径，可以是绝对路径或相对于 `directory` 的路径。
    pub file: PathBuf,
    /// 生成器提供时使用的参数数组形式。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Vec<String>>,
    /// 生成器提供时使用的命令字符串形式。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// 可选的编译器输出路径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

impl CompileCommand {
    /// 解析源文件路径。相对的 `directory` 以数据库所在目录为基准。
    /// 保留可能经过符号链接的 `..` 路径段。
    #[must_use]
    pub fn source(&self, database_dir: &Path) -> PathBuf {
        database_dir.join(&self.directory).join(&self.file)
    }

    /// 按宿主平台的路径语义解析编译器可执行文件路径。
    ///
    /// 存在 `arguments` 时优先使用它。`command` 字符串只解析首个可执行文件 token，
    /// 不执行或解释其余内容；仅支持可执行文件路径外层的一对单引号或双引号，不处理
    /// shell 转义。需要完整、可移植的参数引用语义时应使用 `arguments`。反斜杠会原样
    /// 保留，避免破坏带引号的 Windows 路径。单独的可执行文件名保持原名，实际搜索
    /// 路径由调用方提供。显式相对路径以编译工作目录为基准，解析方式与源文件一致。
    ///
    /// # Errors
    /// 当两种表示都不存在、可执行文件为空或缺失，或引号格式错误时返回错误。
    pub fn compiler(&self, database_dir: &Path) -> Result<PathBuf, String> {
        let executable = if let Some(arguments) = &self.arguments {
            arguments
                .first()
                .map(String::as_str)
                .ok_or_else(|| "compile command arguments are empty".to_owned())?
        } else {
            let command = self
                .command
                .as_deref()
                .ok_or_else(|| "compile command has neither arguments nor command".to_owned())?;
            parse_command_executable(command)?
        };

        if executable.trim().is_empty() || executable.contains('\0') {
            return Err("compile command has an empty or malformed compiler executable".into());
        }
        let path = Path::new(executable);
        if path
            .file_name()
            .is_some_and(|name| name == path.as_os_str())
        {
            return Ok(path.to_path_buf());
        }
        Ok(database_dir.join(&self.directory).join(path))
    }
}

/// 原样反序列化编译数据库，保留相对工作目录。合并或异地写回前使用 [read_bound]。
///
/// # Errors
/// 文件无法读取或 JSON 无效时返回带路径上下文的错误。
pub fn read(path: &Path) -> Result<Vec<CompileCommand>, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("reading {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("parsing {}: {error}", path.display()))
}

/// 将相对工作目录绑定到输入数据库所在目录，供调用方逐库读取后合并。
///
/// 相对输入路径以当前工作目录为基准。数据库本身是符号链接时以链接所在位置为准，
/// 不解析链接或折叠 Unix 路径中的 `..`。绝对工作目录、其他字段和同源多配置均保留。
///
/// # Errors
/// 除 [read] 的错误外，无法定位数据库父目录或工作目录仍依赖 Windows
/// 盘符当前目录（例如 `C:work`）时返回带数据库路径的错误。
pub fn read_bound(path: &Path) -> Result<Vec<CompileCommand>, String> {
    let absolute = std::path::absolute(path)
        .map_err(|error| format!("locating {}: {error}", path.display()))?;
    let base = absolute
        .parent()
        .ok_or_else(|| format!("missing parent for {}", path.display()))?;
    let mut commands = read(&absolute)?;
    for command in &mut commands {
        if command.directory.is_relative() {
            let bound = base.join(&command.directory);
            if !bound.is_absolute() {
                return Err(format!(
                    "cannot bind directory {} in {}",
                    command.directory.display(),
                    path.display()
                ));
            }
            command.directory = bound;
        }
    }
    Ok(commands)
}

/// 普通文件内容相同时保留原文件，否则在目标目录暂存完整 JSON 后重命名发布。
/// 相对路径以进程当前目录为基准。调用方应保证父目录可信，并串行化同一目标的写入。
///
/// # Errors
/// 父目录必须存在。序列化、写入或发布失败时返回带目标路径的错误，已有数据库保持可读。
pub fn write(path: &Path, commands: &[CompileCommand]) -> Result<(), String> {
    write_staged(path, commands).map_err(|error| format!("writing {}: {error}", path.display()))
}

fn write_staged(path: &Path, commands: &[CompileCommand]) -> io::Result<()> {
    let parent = path.parent().filter(|dir| !dir.as_os_str().is_empty());
    let parent = parent.unwrap_or_else(|| Path::new("."));
    let previous = crate::regular_file_len(path);
    // 暂存工具会自动建目录，先拒绝缺失的父目录，避免无效发布还要编码整个库。
    if previous.is_none() {
        fs::metadata(parent)?;
    }
    // 以旧库长度预估容量，按命令数限制预分配，避免异常旧文件支配内存用量。
    let capacity = previous
        .unwrap_or_default()
        .min(commands.len().saturating_mul(1024));
    let mut bytes = Vec::with_capacity(capacity);
    serde_json::to_writer_pretty(&mut bytes, commands).map_err(io::Error::other)?;
    if previous == Some(bytes.len()) && crate::contents_match(path, &bytes) {
        return Ok(());
    }
    let staging = Staging::create(parent, "compile-database")?;
    let candidate = staging.path().join("compile_commands.json");
    fs::write(&candidate, bytes)?;
    fs::rename(candidate, path)
}

fn parse_command_executable(command: &str) -> Result<&str, String> {
    let command = command.trim_start();
    if command.is_empty() {
        return Err("compile command is empty".into());
    }

    let first = command.as_bytes()[0];
    if first == b'"' || first == b'\'' {
        let quote = char::from(first);
        let quoted = &command[1..];
        let end = quoted
            .find(quote)
            .ok_or_else(|| "compiler executable has an unclosed quote".to_owned())?;
        if cfg!(unix)
            && quote == '"'
            && quoted.as_bytes()[..=end].windows(2).any(|pair| {
                pair[0] == b'\\' && matches!(pair[1], b'\\' | b'"' | b'$' | b'`' | b'\n')
            })
        {
            return Err("compiler executable uses unsupported escaping".into());
        }
        let executable = &quoted[..end];
        let remainder = &quoted[end + quote.len_utf8()..];
        if remainder
            .chars()
            .next()
            .is_some_and(|character| !character.is_whitespace())
        {
            return Err("compiler executable quote is not followed by whitespace".into());
        }
        if executable.is_empty() {
            return Err("compiler executable is empty".into());
        }
        Ok(executable)
    } else {
        let executable = command
            .split_whitespace()
            .next()
            .ok_or_else(|| "compile command has no compiler executable".to_owned())?;
        if executable.contains(['"', '\'']) || (cfg!(unix) && executable.contains('\\')) {
            return Err("compiler executable uses unsupported quoting or escaping".into());
        }
        Ok(executable)
    }
}

/// 按宿主平台规则拆分编译命令字符串（Windows 遵循 `CommandLineToArgvW` 引号与反斜杠规则，
/// 非 Windows 使用 POSIX `shlex`）。
///
/// # Errors
/// 命令包含内嵌 NUL 或未闭合引号时返回错误。
pub fn split_command(command: &str) -> Result<Vec<String>, String> {
    #[cfg(windows)]
    {
        split_windows_command(command)
    }
    #[cfg(not(windows))]
    {
        if command.contains('\0') {
            return Err("compile command contains NUL".into());
        }
        shlex::split(command).ok_or_else(|| "compile command contains invalid quoting".into())
    }
}

/// 用纯安全 Rust 解析 Windows 编译命令行。
///
/// 约定：忽略前导空格与制表符，空串或纯空白返回空数组，拒绝内嵌 NUL 与未闭合引号。
/// `argv[0]` 不解释反斜杠转义，仅支持外层成对双引号；`argv[1..]` 遵循 `2n`/`2n+1`
/// 反斜杠与引号规则，引号内的 `""` 输出单个 `"` 并退出引号态。
#[cfg(any(windows, test))]
fn split_windows_command(command: &str) -> Result<Vec<String>, String> {
    if command.contains('\0') {
        return Err("compile command contains NUL".into());
    }
    let mut chars = command.chars().peekable();
    let skip_ws = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
        while matches!(chars.peek(), Some(' ' | '\t')) {
            chars.next();
        }
    };
    skip_ws(&mut chars);
    if chars.peek().is_none() {
        return Ok(Vec::new());
    }

    // `argv[0]`（程序名）不解释反斜杠转义，仅支持外层成对双引号。
    let mut arguments = Vec::new();
    let mut program = String::new();
    if chars.peek() == Some(&'"') {
        chars.next();
        let mut closed = false;
        for ch in chars.by_ref() {
            if ch == '"' {
                closed = true;
                break;
            }
            program.push(ch);
        }
        if !closed {
            return Err("compile command has an unclosed quote".into());
        }
    } else {
        while let Some(&ch) = chars.peek() {
            if ch == ' ' || ch == '\t' {
                break;
            }
            program.push(ch);
            chars.next();
        }
    }
    arguments.push(program);

    // `argv[1..]` 遵循 2n / 2n+1 反斜杠与双引号规则。
    loop {
        skip_ws(&mut chars);
        if chars.peek().is_none() {
            break;
        }
        let mut arg = String::new();
        let mut in_quotes = false;
        while let Some(&ch) = chars.peek() {
            if !in_quotes && (ch == ' ' || ch == '\t') {
                break;
            }
            if ch == '\\' {
                let mut backslashes = 0usize;
                while chars.peek() == Some(&'\\') {
                    backslashes += 1;
                    chars.next();
                }
                if chars.peek() == Some(&'"') {
                    for _ in 0..(backslashes / 2) {
                        arg.push('\\');
                    }
                    if backslashes % 2 == 1 {
                        arg.push('"');
                        chars.next();
                    }
                } else {
                    for _ in 0..backslashes {
                        arg.push('\\');
                    }
                }
            } else if ch == '"' {
                chars.next();
                if in_quotes && chars.peek() == Some(&'"') {
                    arg.push('"');
                    chars.next();
                    in_quotes = false;
                } else {
                    in_quotes = !in_quotes;
                }
            } else {
                arg.push(ch);
                chars.next();
            }
        }
        if in_quotes {
            return Err("compile command has an unclosed quote".into());
        }
        arguments.push(arg);
    }
    Ok(arguments)
}

fn is_excluded_include(directory: &Path, path: &str, canonical_root: Option<&Path>) -> bool {
    let Some(root) = canonical_root else {
        return false;
    };
    // 只有实际路径可解析且确认位于根内时才排除；不存在或不可访问时保守保留。
    directory
        .join(path)
        .canonicalize()
        .is_ok_and(|candidate| candidate.starts_with(root))
}

/// 移除位于 `root` 下的 include 参数（将命令规范化为 `arguments` 形式），
/// 同时保留其余头文件与编译选项。调用前应通过 [read_bound] 确保 `command.directory` 为绝对路径。
///
/// # Errors
/// 当命令缺失、包含未展开的 `@response` 文件、含 `-Xclang`/`/clang:` 转发的 include 参数、
/// 拆词失败或 include 开关缺少路径参数时返回错误。
pub fn exclude_include_root(command: &mut CompileCommand, root: &Path) -> Result<(), String> {
    let arguments = if let Some(arguments) = &command.arguments {
        arguments.clone()
    } else {
        split_command(
            command
                .command
                .as_deref()
                .ok_or("compile command has neither arguments nor command")?,
        )?
    };
    if let Some(response) = arguments.iter().find(|arg| arg.starts_with('@')) {
        return Err(format!(
            "compile command contains unexpanded response file: {response}"
        ));
    }
    let prefixes = [
        "-isystem",
        "-imsvc",
        "-iframework",
        "/external:I",
        "-external:I",
        "-I",
        "-F",
        "/I",
    ];
    let forwarded_prefixes = [
        "-isystem",
        "-internal-isystem",
        "-internal-externc-isystem",
        "-isystem-after",
        "-idirafter",
        "-iquote",
        "-imsvc",
        "-iframework",
        "/external:I",
        "-external:I",
        "-I",
        "-F",
        "/I",
    ];
    if arguments.windows(2).any(|pair| {
        pair[0] == "-Xclang"
            && forwarded_prefixes
                .iter()
                .any(|prefix| pair[1].starts_with(prefix))
    }) || arguments.iter().any(|arg| {
        arg.strip_prefix("/clang:").is_some_and(|rest| {
            forwarded_prefixes
                .iter()
                .any(|prefix| rest.starts_with(prefix))
        })
    }) {
        return Err("compile command contains forwarded include flag".into());
    }
    let canonical_root = root.canonicalize().ok();
    let working_directory = &command.directory;
    let mut filtered = Vec::new();
    let mut args = arguments.into_iter();
    while let Some(arg) = args.next() {
        if prefixes.contains(&arg.as_str()) {
            let path = args
                .next()
                .ok_or_else(|| format!("{arg} is missing path"))?;
            if !is_excluded_include(working_directory, &path, canonical_root.as_deref()) {
                filtered.extend([arg, path]);
            }
        } else if !prefixes.iter().any(|prefix| {
            arg.strip_prefix(prefix).is_some_and(|path| {
                is_excluded_include(working_directory, path, canonical_root.as_deref())
            })
        }) {
            filtered.push(arg);
        }
    }
    command.arguments = Some(filtered);
    command.command = None;
    Ok(())
}

#[cfg(test)]
mod tests;
