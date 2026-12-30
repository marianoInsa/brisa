//! Habilidades de verificación locales `verify-*`, Proof Bar, drift y pinning (`RF-036`, `ADR-010`).

use crate::error::LearnError;
use crate::skill_parser::{inspect_skill_md, MAX_SKILL_BYTES};
use crate::skill_store::{
    contains_policy_override, validate_skill_content, validate_skill_id, SkillStore,
};
use brisa_core::platform::{open_file_nofollow, resolve_within_workspace};
use brisa_core::security::{sanitize_untrusted_text, SubprocessEnv};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub const VERIFY_ID_PREFIX: &str = "verify-";
pub const MAX_VERIFY_FILE_BYTES: usize = MAX_SKILL_BYTES;
pub const MAX_VERIFY_TREE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_VERIFY_FILES: usize = 256;
pub const MAX_VERIFY_DEPTH: usize = 8;
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 64 * 1024;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Secciones fijas obligatorias en cada `references/features/*.md`.
pub const FEATURE_SECTIONS: [&str; 4] = [
    "Sub-features",
    "Ruta de usuario",
    "Comandos de driver",
    "Gotchas / qué suele mentir",
];

const OBSERVABLE_WAIT_MARKERS: &[&str] = &[
    "wait-settle",
    "wait_settle",
    "wait_for",
    "wait-for",
    "wait_until",
    "wait-until",
    "expect.poll",
    "poll_until",
    "until_visible",
    "wait_visible",
    "wait_ready",
    "wait-ready",
];

const SIDE_EFFECT_MARKERS: &[&str] = &[
    "assert",
    "expect(",
    "expect.",
    "verify_",
    "verify ",
    "curl",
    "http://",
    "https://",
    "sqlite",
    "select ",
    "insert ",
    "update ",
    "delete ",
    "file_exists",
    "exists(",
    "stat ",
    "reload",
    "recarg",
    "reinici",
    "side_effect",
    "efecto",
    "persist",
    "cookie",
    "database",
    "db_",
    "grep ",
    "cat ",
    "diff ",
];

const WORKSPACE_FILE_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "py", "go", "java", "rb", "sh", "json", "toml", "yaml", "yml",
    "md", "html", "css", "sql",
];

/// Habilidad de verificación `verify-*` validada desde `<raíz>/.agents/skills/verify-<dominio>/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifySkill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub doctor: String,
    pub features_order: Vec<String>,
    pub tree_hash: String,
    pub skill_dir: PathBuf,
}

/// Snapshot determinista de pin de una habilidad `verify-*` para preview/confirmación atómica.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyPinSnapshot {
    pub id: String,
    pub doctor: String,
    pub tree_hash: String,
    pub files: BTreeMap<String, String>,
    pub skill_md_hash: String,
    pub pinned_tree_hash: Option<String>,
    pub pinned_skill_md_hash: Option<String>,
    pub token: String,
}

/// Resultado de ejecutar una herramienta externa aislada (`env_clear()` + timeout + salida acotada).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolatedOutput {
    pub exit_code: Option<i32>,
    pub success: bool,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
}

/// Reporte determinista de `/verify maintain` contra drift del mapa de features.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriftReport {
    pub missing_features: Vec<String>,
    pub obsolete_features: Vec<String>,
    pub missing_paths: Vec<String>,
    pub invalid_commands: Vec<String>,
    pub proof_bar_violations: Vec<String>,
}

impl DriftReport {
    pub fn is_clean(&self) -> bool {
        self.missing_features.is_empty()
            && self.obsolete_features.is_empty()
            && self.missing_paths.is_empty()
            && self.invalid_commands.is_empty()
            && self.proof_bar_violations.is_empty()
    }
}

/// Valida y parsea una habilidad `verify-*` desde el workspace.
pub fn parse_verify_skill(workspace_root: &Path, id: &str) -> Result<VerifySkill, LearnError> {
    validate_verify_id(id)?;
    let rel = Path::new(".agents").join("skills").join(id);
    let skill_dir = resolve_within_workspace(workspace_root, &rel, false)?;
    parse_verify_skill_dir(&skill_dir)
}

/// Valida y parsea una habilidad `verify-*` desde su directorio.
pub fn parse_verify_skill_dir(skill_dir: &Path) -> Result<VerifySkill, LearnError> {
    let files = collect_verify_tree_bytes(skill_dir)?;
    parse_verify_from_files(skill_dir, &files)
}

fn parse_verify_from_files(
    skill_dir: &Path,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<VerifySkill, LearnError> {
    ensure_real_dir(skill_dir, "directorio verify")?;
    let canonical_dir = fs::canonicalize(skill_dir)?;
    let skill_dir = canonical_dir.as_path();
    let id = skill_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| LearnError::Validation("directorio verify sin nombre válido".to_string()))?
        .to_string();
    validate_verify_id(&id)?;

    let raw = utf8_from_verify_files(files, "SKILL.md", MAX_VERIFY_FILE_BYTES)?;
    let clean = validate_skill_content(&raw, true)?;
    let inspection = inspect_skill_md(&clean)
        .ok_or_else(|| LearnError::Validation("SKILL.md verify no parseable".to_string()))?;
    let doctor = inspection
        .doctor
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if doctor.is_empty() {
        return Err(LearnError::Validation(
            "habilidad verify requiere metadata.brisa.doctor".to_string(),
        ));
    }
    parse_command_line(&doctor)?;
    validate_proof_bar_forbidden(&doctor)?;

    let references_dir = skill_dir.join("references");
    ensure_real_dir(&references_dir, "references")?;
    let features_dir = references_dir.join("features");
    ensure_real_dir(&features_dir, "references/features")?;
    let readme_raw = utf8_from_verify_files(
        files,
        "references/features/README.md",
        MAX_VERIFY_FILE_BYTES,
    )?;
    let features_order = parse_feature_order(&readme_raw);
    if features_order.is_empty() {
        return Err(LearnError::Validation(
            "references/features/README.md debe declarar el orden de barrido con al menos un .md"
                .to_string(),
        ));
    }
    let mut order_set = BTreeSet::new();
    for name in &features_order {
        if !is_safe_feature_name(name) {
            return Err(LearnError::Validation(format!(
                "nombre de feature inválido en README.md: '{name}'"
            )));
        }
        if !order_set.insert(name.clone()) {
            return Err(LearnError::Validation(format!(
                "feature duplicada en README.md: '{name}'"
            )));
        }
    }

    let mut disk_features: Vec<String> = files
        .keys()
        .filter_map(|key| key.strip_prefix("references/features/"))
        .filter(|rest| {
            !rest.contains('/') && rest.ends_with(".md") && !rest.eq_ignore_ascii_case("README.md")
        })
        .map(str::to_string)
        .collect();
    disk_features.sort();
    if disk_features.len() > MAX_VERIFY_FILES {
        return Err(LearnError::Validation(format!(
            "references/features excede el máximo de {MAX_VERIFY_FILES} archivos"
        )));
    }
    for name in &features_order {
        if !disk_features.contains(name) {
            return Err(LearnError::Validation(format!(
                "feature listada en README.md no existe: '{name}'"
            )));
        }
    }
    for name in &disk_features {
        if !order_set.contains(name) {
            return Err(LearnError::Validation(format!(
                "feature no listada en README.md: '{name}'"
            )));
        }
    }

    let mut total_feature_bytes = 0usize;
    for name in &features_order {
        let key = format!("references/features/{name}");
        let content = utf8_from_verify_files(files, &key, MAX_VERIFY_FILE_BYTES)?;
        total_feature_bytes = total_feature_bytes.saturating_add(content.len());
        if total_feature_bytes > MAX_VERIFY_TREE_BYTES {
            return Err(LearnError::Validation(format!(
                "references excede el tope total de {MAX_VERIFY_TREE_BYTES} bytes"
            )));
        }
        let sections = parse_feature_sections(&content).ok_or_else(|| {
            LearnError::Validation(format!("feature '{name}' no contiene secciones válidas"))
        })?;
        for required in FEATURE_SECTIONS {
            let key = normalize_heading(required);
            let body = sections.get(&key).map(String::as_str).unwrap_or("");
            if body.trim().is_empty() {
                return Err(LearnError::Validation(format!(
                    "feature '{name}' requiere sección '{required}' con contenido"
                )));
            }
        }
        let driver = sections
            .get(&normalize_heading("Comandos de driver"))
            .map(String::as_str)
            .unwrap_or("");
        let commands = extract_driver_commands(driver);
        if commands.is_empty() {
            return Err(LearnError::Validation(format!(
                "feature '{name}' requiere comandos reales en 'Comandos de driver'"
            )));
        }
        validate_proof_bar(&commands.join("\n")).map_err(|err| {
            LearnError::Validation(format!("feature '{name}' incumple Proof Bar: {err}"))
        })?;
    }

    let journeys = utf8_from_verify_files(
        files,
        "references/multi-surface-journeys.md",
        MAX_VERIFY_FILE_BYTES,
    )?;
    if journeys.trim().is_empty() {
        return Err(LearnError::Validation(
            "references/multi-surface-journeys.md está vacío".to_string(),
        ));
    }

    let tree_hash = tree_hash_from_bytes(files);
    Ok(VerifySkill {
        id,
        name: inspection.name.unwrap_or_default(),
        description: inspection.description.unwrap_or_default(),
        doctor,
        features_order,
        tree_hash,
        skill_dir: skill_dir.to_path_buf(),
    })
}

fn utf8_from_verify_files(
    files: &BTreeMap<String, Vec<u8>>,
    key: &str,
    max_bytes: usize,
) -> Result<String, LearnError> {
    let bytes = files
        .get(key)
        .ok_or_else(|| LearnError::NotFound(format!("archivo verify ausente: {key}")))?;
    if bytes.len() > max_bytes {
        return Err(LearnError::Validation(format!(
            "{key} excede el tope de {max_bytes} bytes"
        )));
    }
    let raw = String::from_utf8(bytes.clone())
        .map_err(|_| LearnError::Validation(format!("{key} no es UTF-8")))?;
    let clean = sanitize_untrusted_text(&raw);
    if clean.len() > max_bytes {
        return Err(LearnError::Validation(format!(
            "{key} excede el tope de {max_bytes} bytes tras saneado"
        )));
    }
    if contains_policy_override(&clean) {
        return Err(LearnError::Validation(format!(
            "{key} intenta anular políticas globales o el modo de aprobación"
        )));
    }
    Ok(clean)
}

/// Valida que el id sea `verify-<dominio>` con formato de slug seguro.
pub fn validate_verify_id(id: &str) -> Result<(), LearnError> {
    validate_skill_id(id)?;
    if !id.starts_with(VERIFY_ID_PREFIX) || id.len() <= VERIFY_ID_PREFIX.len() {
        return Err(LearnError::Validation(format!(
            "id de verificación debe iniciar con '{VERIFY_ID_PREFIX}'"
        )));
    }
    Ok(())
}

fn ensure_real_dir(path: &Path, label: &str) -> Result<(), LearnError> {
    let meta = fs::symlink_metadata(path)
        .map_err(|err| LearnError::NotFound(format!("{label} {}: {err}", path.display())))?;
    if meta.file_type().is_symlink() {
        return Err(LearnError::Validation(format!(
            "{label} es symlink no permitido: {}",
            path.display()
        )));
    }
    if !meta.file_type().is_dir() {
        return Err(LearnError::Validation(format!(
            "{label} no es directorio: {}",
            path.display()
        )));
    }
    Ok(())
}

fn validate_proof_bar_forbidden(input: &str) -> Result<(), LearnError> {
    let clean = sanitize_untrusted_text(input);
    if clean.trim().is_empty() {
        return Err(LearnError::Validation(
            "comando vacío en Proof Bar".to_string(),
        ));
    }
    let lower = clean.to_lowercase();
    if contains_word(&lower, "sleep") {
        return Err(LearnError::Validation(
            "Proof Bar rechaza 'sleep' fijo; usa espera por estado observable (wait-settle)"
                .to_string(),
        ));
    }
    if contains_word(&lower, "eval") {
        return Err(LearnError::Validation(
            "Proof Bar rechaza invocar handlers internos por 'eval' como prueba primaria"
                .to_string(),
        ));
    }
    Ok(())
}

/// Proof Bar determinista: exige espera observable y efecto secundario real; rechaza `sleep`
/// fijos y ejecución de handlers internos mediante `eval`.
///
/// Límite conocido: es una validación determinista por tokens sobre los comandos reales
/// extraídos (sin parser shell completo); `doctor` valida solo patrones prohibidos.
pub fn validate_proof_bar(input: &str) -> Result<(), LearnError> {
    validate_proof_bar_forbidden(input)?;
    let clean = sanitize_untrusted_text(input);
    let lower = clean.to_lowercase();
    if !OBSERVABLE_WAIT_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
    {
        return Err(LearnError::Validation(
            "Proof Bar requiere espera por estado observable (wait-settle/wait_for/poll_until)"
                .to_string(),
        ));
    }
    if !SIDE_EFFECT_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
    {
        return Err(LearnError::Validation(
            "Proof Bar requiere verificar efectos secundarios reales (persistencia/red/recarga)"
                .to_string(),
        ));
    }
    Ok(())
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    for (idx, _) in haystack.match_indices(needle) {
        let before = haystack[..idx].chars().next_back();
        let after = haystack[idx + needle.len()..].chars().next();
        let left_ok = before.map(|c| !c.is_alphanumeric()).unwrap_or(true);
        let right_ok = after.map(|c| !c.is_alphanumeric()).unwrap_or(true);
        if left_ok && right_ok {
            return true;
        }
    }
    false
}

/// Parsea una línea de comando en programa + argumentos sin invocar shell.
pub fn parse_command_line(line: &str) -> Result<Vec<String>, LearnError> {
    if line
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\t' | '\n' | '\r'))
    {
        return Err(LearnError::Validation(
            "comando contiene caracteres de control no permitidos".to_string(),
        ));
    }
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut has_token = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    has_token = true;
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                        has_token = true;
                    }
                }
                c if c.is_whitespace() => {
                    if has_token {
                        args.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                }
                c => {
                    current.push(c);
                    has_token = true;
                }
            },
        }
    }
    if quote.is_some() {
        return Err(LearnError::Validation(
            "comando con comillas sin cerrar".to_string(),
        ));
    }
    if has_token {
        args.push(current);
    }
    if args.is_empty() || args[0].is_empty() {
        return Err(LearnError::Validation("comando vacío".to_string()));
    }
    Ok(args)
}

/// Ejecuta una línea de comando como subproceso aislado (`env_clear()` + allowlist segura).
pub fn run_verify_command(
    command_line: &str,
    cwd: &Path,
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<IsolatedOutput, LearnError> {
    let parts = parse_command_line(command_line)?;
    run_isolated_command(&parts[0], &parts[1..], cwd, timeout, max_output_bytes)
}

/// Ejecuta el paso obligatorio `doctor` de una habilidad `verify-*`.
pub fn run_doctor(
    skill: &VerifySkill,
    workspace_root: &Path,
    timeout: Duration,
) -> Result<IsolatedOutput, LearnError> {
    run_verify_command(
        &skill.doctor,
        workspace_root,
        timeout,
        DEFAULT_MAX_OUTPUT_BYTES,
    )
}

/// Ejecuta un programa externo aislado con salida acotada y timeout determinista.
pub fn run_isolated_command(
    program: &str,
    args: &[String],
    cwd: &Path,
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<IsolatedOutput, LearnError> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
    SubprocessEnv::new().apply_std(&mut cmd);
    let mut child = cmd.spawn()?;
    let child_pid = child.id();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| LearnError::Validation("stdout no disponible".to_string()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| LearnError::Validation("stderr no disponible".to_string()))?;
    let (tx, rx) = mpsc::channel::<(u8, (Vec<u8>, bool))>();
    let out_tx = tx.clone();
    let err_tx = tx.clone();
    let _stdout_handle = thread::spawn(move || {
        let _ = out_tx.send((0, read_bounded(stdout, max_output_bytes)));
    });
    let _stderr_handle = thread::spawn(move || {
        let _ = err_tx.send((1, read_bounded(stderr, max_output_bytes)));
    });
    drop(tx);

    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break Some(status),
            None => {
                if start.elapsed() >= timeout {
                    kill_process_tree(&mut child, child_pid);
                    let status = child.wait().ok();
                    timed_out = true;
                    break status;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
    };

    let mut out_bytes = Vec::new();
    let mut err_bytes = Vec::new();
    let mut truncated = false;
    let mut received = 0usize;
    let deadline = Instant::now() + Duration::from_millis(200);
    while received < 2 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            truncated = true;
            break;
        }
        match rx.recv_timeout(remaining) {
            Ok((0, (bytes, trunc))) => {
                out_bytes = bytes;
                truncated |= trunc;
                received += 1;
            }
            Ok((_, (bytes, trunc))) => {
                err_bytes = bytes;
                truncated |= trunc;
                received += 1;
            }
            Err(_) => {
                truncated = true;
                break;
            }
        }
    }
    if received < 2 && !timed_out {
        // Un nieto pudo heredar los pipes; limpia el grupo y no espera hilos indefinidamente.
        kill_process_group(child_pid);
        truncated = true;
    }

    let exit_code = status.and_then(|status| status.code());
    let success = status.map(|status| status.success()).unwrap_or(false) && !timed_out;
    Ok(IsolatedOutput {
        exit_code,
        success,
        timed_out,
        stdout: sanitize_untrusted_text(&String::from_utf8_lossy(&out_bytes)),
        stderr: sanitize_untrusted_text(&String::from_utf8_lossy(&err_bytes)),
        truncated,
    })
}

fn kill_process_tree(child: &mut std::process::Child, pid: u32) {
    kill_process_group(pid);
    let _ = child.kill();
}

#[cfg(unix)]
fn kill_process_group(pid: u32) {
    let mut cmd = Command::new("/bin/kill");
    cmd.args(["-KILL", &format!("-{pid}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    SubprocessEnv::new().apply_std(&mut cmd);
    let _ = cmd.status();
}

#[cfg(windows)]
fn kill_process_group(pid: u32) {
    // shortcut: sin Job Object (requiere unsafe) taskkill /T mata el árbol mientras el hijo vive;
    // si el hijo ya murió y un nieto conserva pipes, los nietos pueden quedar huérfanos.
    use std::path::PathBuf;
    let system_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let taskkill = system_root.join("System32").join("taskkill.exe");
    let program = if taskkill.is_absolute() {
        taskkill
    } else {
        PathBuf::from(r"C:\Windows\System32\taskkill.exe")
    };
    let mut cmd = Command::new(program);
    cmd.args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    SubprocessEnv::new().apply_std(&mut cmd);
    let _ = cmd.status();
}

#[cfg(not(any(unix, windows)))]
fn kill_process_group(_pid: u32) {}

fn read_bounded<R: Read>(mut reader: R, max_bytes: usize) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut truncated = false;
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() < max_bytes {
                    let take = (max_bytes - out.len()).min(n);
                    out.extend_from_slice(&buf[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (out, truncated)
}

/// `/verify maintain`: detecta drift entre el mapa de features y el workspace.
pub fn check_drift(workspace_root: &Path, skill_dir: &Path) -> Result<DriftReport, LearnError> {
    resolve_within_workspace(workspace_root, skill_dir, false)?;
    ensure_real_dir(skill_dir, "directorio verify")?;
    let mut report = DriftReport::default();
    let references_dir = skill_dir.join("references");
    ensure_real_dir(&references_dir, "references")?;
    let features_dir = references_dir.join("features");
    ensure_real_dir(&features_dir, "references/features")?;
    let readme_path = features_dir.join("README.md");
    let order = if readme_path.exists() {
        let raw = read_utf8_bounded(&readme_path, MAX_VERIFY_FILE_BYTES)?;
        parse_feature_order(&raw)
    } else {
        report.missing_features.push("README.md".to_string());
        Vec::new()
    };
    let disk_features: BTreeSet<String> = list_feature_files(&features_dir)?.into_iter().collect();
    if disk_features.len() > MAX_VERIFY_FILES {
        return Err(LearnError::Validation(format!(
            "references/features excede el máximo de {MAX_VERIFY_FILES} archivos"
        )));
    }
    let order_set: BTreeSet<String> = order.iter().cloned().collect();

    for name in &order {
        if !disk_features.contains(name) {
            report.missing_features.push(name.clone());
        }
    }
    for name in &disk_features {
        if !order_set.contains(name) {
            report.obsolete_features.push(name.clone());
        }
    }

    for name in &disk_features {
        let Ok(content) = read_utf8_bounded(&features_dir.join(name), MAX_VERIFY_FILE_BYTES) else {
            report
                .invalid_commands
                .push(format!("{name}: no se pudo leer la feature"));
            continue;
        };
        let paths = extract_workspace_paths(&content);
        let mut any_existing = false;
        for path in &paths {
            let exists = workspace_root.join(path).exists();
            if exists {
                any_existing = true;
            } else {
                report.missing_paths.push(path.clone());
            }
        }
        if !paths.is_empty() && !any_existing {
            report.obsolete_features.push(name.clone());
        }

        let sections = parse_feature_sections(&content).unwrap_or_default();
        let driver = sections
            .get(&normalize_heading("Comandos de driver"))
            .map(String::as_str);
        let Some(driver) = driver else {
            report
                .invalid_commands
                .push(format!("{name}: falta sección 'Comandos de driver'"));
            continue;
        };
        let driver_commands = extract_driver_commands(driver);
        if driver_commands.is_empty() {
            report
                .proof_bar_violations
                .push(format!("{name}: sin comandos reales de driver"));
        } else if let Err(err) = validate_proof_bar(&driver_commands.join("\n")) {
            report.proof_bar_violations.push(format!("{name}: {err}"));
        }
        for command in driver_commands {
            match parse_command_line(&command) {
                Ok(parts) => {
                    let first = &parts[0];
                    let path_like = first.starts_with("./")
                        || first.starts_with("../")
                        || (first.contains('/')
                            && !first.starts_with("http://")
                            && !first.starts_with("https://"));
                    if path_like {
                        let candidate = first.strip_prefix("./").unwrap_or(first);
                        if !workspace_root.join(candidate).exists() {
                            report.invalid_commands.push(format!(
                                "{name}: comando referencia ejecutable inexistente '{first}'"
                            ));
                        }
                    }
                }
                Err(err) => report
                    .invalid_commands
                    .push(format!("{name}: comando inválido '{command}': {err}")),
            }
        }
    }

    for field in [
        &mut report.missing_features,
        &mut report.obsolete_features,
        &mut report.missing_paths,
        &mut report.invalid_commands,
        &mut report.proof_bar_violations,
    ] {
        field.sort();
        field.dedup();
    }
    Ok(report)
}

/// Alias del comando `/verify maintain`.
pub fn verify_maintain(workspace_root: &Path, skill_dir: &Path) -> Result<DriftReport, LearnError> {
    check_drift(workspace_root, skill_dir)
}

/// SHA-256 determinista del árbol `SKILL.md` + `references/**` (rutas ordenadas, sin symlinks).
pub fn compute_verify_tree_hash(skill_dir: &Path) -> Result<String, LearnError> {
    let files = collect_verify_tree_bytes(skill_dir)?;
    Ok(tree_hash_from_bytes(&files))
}

pub(crate) fn compute_verify_tree_hash_with_skill_md(
    skill_dir: &Path,
    skill_md: &[u8],
) -> Result<String, LearnError> {
    if skill_md.len() > MAX_VERIFY_FILE_BYTES {
        return Err(LearnError::Validation(format!(
            "SKILL.md excede el tope de {MAX_VERIFY_FILE_BYTES} bytes"
        )));
    }
    ensure_real_dir(skill_dir, "directorio verify")?;
    let mut files = BTreeMap::new();
    files.insert("SKILL.md".to_string(), skill_md.to_vec());
    let references = skill_dir.join("references");
    if references.exists() {
        ensure_real_dir(&references, "references")?;
        let mut limits = TreeLimits::default();
        collect_tree_files(
            &references,
            Path::new("references"),
            &mut files,
            &mut limits,
            0,
        )?;
    }
    if files.len() > MAX_VERIFY_FILES {
        return Err(LearnError::Validation(format!(
            "árbol verify excede el máximo de {MAX_VERIFY_FILES} archivos"
        )));
    }
    let total: usize = files.values().map(Vec::len).sum();
    if total > MAX_VERIFY_TREE_BYTES {
        return Err(LearnError::Validation(format!(
            "árbol verify excede el tope total de {MAX_VERIFY_TREE_BYTES} bytes"
        )));
    }
    Ok(tree_hash_from_bytes(&files))
}

fn tree_hash_from_bytes(files: &BTreeMap<String, Vec<u8>>) -> String {
    let mut hasher = Sha256::new();
    for (rel, bytes) in files {
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn collect_verify_tree_bytes(skill_dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, LearnError> {
    ensure_real_dir(skill_dir, "directorio verify")?;
    let mut files = BTreeMap::new();
    let skill_md = skill_dir.join("SKILL.md");
    let bytes = read_regular_bytes(&skill_md, MAX_VERIFY_FILE_BYTES)?;
    files.insert("SKILL.md".to_string(), bytes);
    let references = skill_dir.join("references");
    if references.exists() {
        ensure_real_dir(&references, "references")?;
        let mut limits = TreeLimits::default();
        collect_tree_files(
            &references,
            Path::new("references"),
            &mut files,
            &mut limits,
            0,
        )?;
    }
    if files.len() > MAX_VERIFY_FILES {
        return Err(LearnError::Validation(format!(
            "árbol verify excede el máximo de {MAX_VERIFY_FILES} archivos"
        )));
    }
    let total: usize = files.values().map(Vec::len).sum();
    if total > MAX_VERIFY_TREE_BYTES {
        return Err(LearnError::Validation(format!(
            "árbol verify excede el tope total de {MAX_VERIFY_TREE_BYTES} bytes"
        )));
    }
    Ok(files)
}

/// Mapa determinista ruta relativa (`SKILL.md`, `references/...`) -> SHA-256 por archivo.
pub fn verify_tree_file_hashes(skill_dir: &Path) -> Result<BTreeMap<String, String>, LearnError> {
    let files = collect_verify_tree_bytes(skill_dir)?;
    Ok(tree_file_hashes_from_bytes(&files))
}

fn tree_file_hashes_from_bytes(files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|(rel, bytes)| (rel.clone(), crate::skill_store::sha256_hex(bytes)))
        .collect()
}

/// SHA-256 de `SKILL.md` con lectura segura acotada `O_NOFOLLOW`.
pub fn verify_skill_md_sha256(skill_dir: &Path) -> Result<String, LearnError> {
    ensure_real_dir(skill_dir, "directorio verify")?;
    let bytes = read_regular_bytes(&skill_dir.join("SKILL.md"), MAX_VERIFY_FILE_BYTES)?;
    Ok(crate::skill_store::sha256_hex(&bytes))
}

#[derive(Default)]
struct TreeLimits {
    files: usize,
    total_bytes: usize,
}

/// Registra el pin SHA-256 del árbol verify en `trusted-repos.json` vía `SkillStore`.
pub fn pin_verify_skill(store: &mut SkillStore, skill_dir: &Path) -> Result<String, LearnError> {
    Ok(store.pin_verify_skill(skill_dir)?.tree_hash)
}

/// Comprueba que el árbol actual coincida con el pin aprobado en `trusted-repos.json`.
pub fn verify_skill_pin(store: &SkillStore, skill_dir: &Path) -> Result<bool, LearnError> {
    let snapshot = store.verify_pin_snapshot(skill_dir)?;
    Ok(snapshot.pinned_tree_hash.as_deref() == Some(snapshot.tree_hash.as_str()))
}

pub(crate) fn build_verify_pin_snapshot(
    skill_dir: &Path,
    pinned_skill_md_hash: Option<String>,
    pinned_tree_hash: Option<String>,
) -> Result<VerifyPinSnapshot, LearnError> {
    let bytes_map = collect_verify_tree_bytes(skill_dir)?;
    let skill = parse_verify_from_files(skill_dir, &bytes_map)?;
    let files = tree_file_hashes_from_bytes(&bytes_map);
    let skill_md_hash = files
        .get("SKILL.md")
        .cloned()
        .ok_or_else(|| LearnError::Validation("snapshot verify sin SKILL.md".to_string()))?;
    let token = verify_pin_token(&skill.id, &skill.doctor, &skill.tree_hash, &files)?;
    Ok(VerifyPinSnapshot {
        id: skill.id,
        doctor: skill.doctor,
        tree_hash: skill.tree_hash,
        files,
        skill_md_hash,
        pinned_tree_hash,
        pinned_skill_md_hash,
        token,
    })
}

fn verify_pin_token(
    id: &str,
    doctor: &str,
    tree_hash: &str,
    files: &BTreeMap<String, String>,
) -> Result<String, LearnError> {
    let files_json = serde_json::to_string(files)?;
    let material = format!("{id}\n{doctor}\n{tree_hash}\n{files_json}");
    Ok(crate::skill_store::sha256_hex(material.as_bytes())[..32].to_string())
}

fn collect_tree_files(
    dir: &Path,
    prefix: &Path,
    files: &mut BTreeMap<String, Vec<u8>>,
    limits: &mut TreeLimits,
    depth: usize,
) -> Result<(), LearnError> {
    if depth > MAX_VERIFY_DEPTH {
        return Err(LearnError::Validation(format!(
            "árbol verify excede profundidad máxima de {MAX_VERIFY_DEPTH}"
        )));
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let meta = fs::symlink_metadata(&path)?;
        let Some(name) = path.file_name() else {
            continue;
        };
        let rel = prefix.join(name);
        if meta.file_type().is_symlink() {
            return Err(LearnError::Validation(format!(
                "symlink no permitido en árbol verify: {}",
                rel.display()
            )));
        }
        if meta.file_type().is_dir() {
            collect_tree_files(&path, &rel, files, limits, depth + 1)?;
        } else if meta.file_type().is_file() {
            limits.files += 1;
            if limits.files > MAX_VERIFY_FILES {
                return Err(LearnError::Validation(format!(
                    "árbol verify excede el máximo de {MAX_VERIFY_FILES} archivos"
                )));
            }
            let key = rel.to_string_lossy().replace('\\', "/");
            let bytes = read_regular_bytes(&path, MAX_VERIFY_FILE_BYTES)?;
            limits.total_bytes = limits.total_bytes.saturating_add(bytes.len());
            if limits.total_bytes > MAX_VERIFY_TREE_BYTES {
                return Err(LearnError::Validation(format!(
                    "árbol verify excede el tope total de {MAX_VERIFY_TREE_BYTES} bytes"
                )));
            }
            files.insert(key, bytes);
        }
    }
    Ok(())
}

fn read_regular_bytes(path: &Path, max_bytes: usize) -> Result<Vec<u8>, LearnError> {
    let meta = fs::symlink_metadata(path)
        .map_err(|err| LearnError::NotFound(format!("archivo {}: {err}", path.display())))?;
    if meta.file_type().is_symlink() {
        return Err(LearnError::Validation(format!(
            "symlink no permitido: {}",
            path.display()
        )));
    }
    if !meta.file_type().is_file() {
        return Err(LearnError::Validation(format!(
            "no es archivo regular: {}",
            path.display()
        )));
    }
    if meta.len() > max_bytes as u64 {
        return Err(LearnError::Validation(format!(
            "{} excede el tope de {max_bytes} bytes",
            path.display()
        )));
    }
    let mut file = open_file_nofollow(path)?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.by_ref()
        .take((max_bytes + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(LearnError::Validation(format!(
            "{} excede el tope de {max_bytes} bytes",
            path.display()
        )));
    }
    Ok(bytes)
}

fn read_utf8_bounded(path: &Path, max_bytes: usize) -> Result<String, LearnError> {
    let bytes = read_regular_bytes(path, max_bytes)?;
    let raw = String::from_utf8(bytes)
        .map_err(|_| LearnError::Validation(format!("{} no es UTF-8", path.display())))?;
    let clean = sanitize_untrusted_text(&raw);
    if clean.len() > max_bytes {
        return Err(LearnError::Validation(format!(
            "{} excede el tope de {max_bytes} bytes tras saneado",
            path.display()
        )));
    }
    if contains_policy_override(&clean) {
        return Err(LearnError::Validation(format!(
            "{} intenta anular políticas globales o el modo de aprobación",
            path.display()
        )));
    }
    Ok(clean)
}

fn list_feature_files(features_dir: &Path) -> Result<Vec<String>, LearnError> {
    ensure_real_dir(features_dir, "references/features")?;
    let mut out = Vec::new();
    for entry in fs::read_dir(features_dir)? {
        let entry = entry?;
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.ends_with(".md") && !name.eq_ignore_ascii_case("README.md") {
            out.push(name.to_string());
        }
    }
    out.sort();
    Ok(out)
}

fn parse_feature_order(readme: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for line in readme.lines() {
        let mut token = String::new();
        for ch in line.chars().chain(std::iter::once(' ')) {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | '/') {
                token.push(ch);
            } else if !token.is_empty() {
                let candidate = token.trim_start_matches("./");
                if candidate.ends_with(".md")
                    && !candidate.eq_ignore_ascii_case("README.md")
                    && !candidate.contains('/')
                    && seen.insert(candidate.to_string())
                {
                    order.push(candidate.to_string());
                }
                token.clear();
            }
        }
    }
    order
}

fn is_safe_feature_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.ends_with(".md")
        && !name.eq_ignore_ascii_case("README.md")
        && !name.contains("..")
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

fn normalize_heading(heading: &str) -> String {
    heading
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn parse_feature_sections(content: &str) -> Option<BTreeMap<String, String>> {
    let mut sections: BTreeMap<String, String> = BTreeMap::new();
    let mut current: Option<String> = None;
    let mut body = String::new();
    let mut saw_heading = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("## ") {
            if let Some(key) = current.take() {
                sections.insert(key, body.trim().to_string());
            }
            body.clear();
            current = Some(normalize_heading(heading));
            saw_heading = true;
        } else if current.is_some() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some(key) = current {
        sections.insert(key, body.trim().to_string());
    }
    if saw_heading {
        Some(sections)
    } else {
        None
    }
}

fn extract_workspace_paths(content: &str) -> Vec<String> {
    let mut out = BTreeSet::new();
    let mut in_tick = false;
    let mut start = 0usize;
    for (idx, ch) in content.char_indices() {
        if ch == '`' {
            if in_tick {
                let span = &content[start..idx];
                if let Some(path) = normalize_workspace_path(span) {
                    out.insert(path);
                }
                in_tick = false;
            } else {
                start = idx + 1;
                in_tick = true;
            }
        }
    }
    out.into_iter().collect()
}

fn normalize_workspace_path(span: &str) -> Option<String> {
    let trimmed = span.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_whitespace)
        || trimmed.starts_with('/')
        || trimmed.starts_with('~')
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.contains('$')
        || trimmed.contains('*')
        || trimmed.contains('{')
        || trimmed.contains('}')
    {
        return None;
    }
    let normalized = trimmed.strip_prefix("./").unwrap_or(trimmed);
    if normalized.is_empty()
        || normalized
            .split('/')
            .any(|part| part.is_empty() || part == ".." || part == ".")
    {
        return None;
    }
    let path_like = normalized.contains('/')
        || normalized
            .rsplit_once('.')
            .map(|(_, ext)| WORKSPACE_FILE_EXTENSIONS.contains(&ext))
            .unwrap_or(false);
    if path_like {
        Some(normalized.to_string())
    } else {
        None
    }
}

fn extract_driver_commands(section: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut in_fence = false;
    for raw_line in section.lines() {
        let line = raw_line.trim();
        if line.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let candidate = if in_fence {
            line
        } else {
            strip_list_marker(line)
        };
        if candidate.is_empty() {
            continue;
        }
        if let Some(span) = first_backtick_span(candidate) {
            if !span.trim().is_empty() {
                commands.push(span.trim().to_string());
            }
        } else {
            commands.push(candidate.to_string());
        }
    }
    commands
}

fn strip_list_marker(line: &str) -> &str {
    let trimmed = line.trim();
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return rest.trim();
        }
    }
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        let rest = &trimmed[digits..];
        if let Some(rest) = rest.strip_prefix(". ") {
            return rest.trim();
        }
    }
    trimmed
}

fn first_backtick_span(line: &str) -> Option<&str> {
    let start = line.find('`')? + 1;
    let end = line[start..].find('`')? + start;
    Some(&line[start..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_bar_rejects_sleep_and_eval_and_accepts_observable_waits() {
        assert!(validate_proof_bar("sleep 5 && curl http://localhost/x").is_err());
        assert!(validate_proof_bar("thread::sleep(50); assert!(true)").is_err());
        assert!(validate_proof_bar("eval('internalHandler()'); wait-settle; curl x").is_err());
        assert!(validate_proof_bar("wait-settle logged_in && assert cookie persisted").is_ok());
        assert!(validate_proof_bar("curl http://127.0.0.1:8080/health").is_err());
    }

    #[test]
    fn command_line_parser_handles_quotes_without_shell() {
        let parts = parse_command_line("sh -c \"printf ok\"").expect("parts");
        assert_eq!(parts, vec!["sh", "-c", "printf ok"]);
        assert!(parse_command_line("sh -c \"unterminated").is_err());
    }
}
