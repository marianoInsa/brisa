# SPIKE-04: Feedback Determinista, Watchers Nativos, Sesiones y `/undo`

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-04` |
| **Tarjeta Kanban** | `KB-004` |
| **Título** | Feedback determinista, watchers nativos, sesiones y `/undo` |
| **Time-box** | 1–2 días |
| **Estado** | `Cerrado` |
| **ADRs que desbloquea** | `ADR-004` |

---

## 1. Pregunta de Decisión

> ¿Cómo implementar un bus de eventos interno con *Change Observer* (watcher nativo + fallback), chequeos sintácticos *parse-only* acotados, sesiones *append-only* y snapshots locales para `/undo`/`/restore` sin tocar el `.git` del usuario ni consumir CPU en reposo?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-024`
- **No Funcionales (`RNF`)**: `RNF-006`, `RNF-009`, `RNF-012`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-004`, `OPT-010`, `OPT-011`, `OPT-013`, `OPT-014`
- **Decisiones Pendientes (`DP`)**: `DP-001`, `DP-002`, `DP-006`, `DP-008`, `DP-013` (cerradas)

## 3. Restricciones No Negociables

1. Prohibido modificar el índice, commits, ramas o hooks del `.git` del repositorio del usuario para implementar `/undo`.
2. Los chequeos automáticos tras ediciones solo pueden *parsear* sintaxis; nunca ejecutar código arbitrario del workspace.
3. Si falla el watcher del SO o el proyecto excede los límites, debe degradar de forma explícita y determinista.

## 4. Alternativas a Evaluar

### Alternativa A: Bus de eventos tipado + `notify` (`inotify`/`ReadDirectoryChangesW`) + almacén `/undo` en árbol de objetos independiente
- **Descripción**: Watchers nativos (extensibles a `FSEvents` en macOS) alimentando actualizaciones incrementales, y snapshots fuera del repositorio en `<brisa_data_dir>/undo` (XDG `~/.local/share/brisa/` en Linux / `%LOCALAPPDATA%\brisa\` en Windows) usando almacenamiento por contenido o reflinks/copia acotada sin tocar `.git` del proyecto ni crear `.brisa/`.
- **Ventajas**: Cero interferencia con el Git del usuario, detección rápida de *stale reads* y limpieza por cuotas en segundo plano.
- **Desventajas / Riesgos**: Requiere manejo cuidadoso de límites de archivos ignorados y cuotas de disco.

### Alternativa B: Snapshots mediante `git` con `GIT_DIR` separado en `<brisa_data_dir>/undo`
- **Descripción**: Invocar `git --git-dir=... --work-tree=...` aislado para empaquetar cambios de cada turno.
- **Ventajas**: Compresión delta automática en packs y restauración exacta de permisos.
- **Desventajas / Riesgos**: Depende de tener `git` en `PATH` y puede tener fricción con repositorios muy grandes o archivos ignorados.

### Alternativa C: Sin watcher continuo; escaneo bajo demanda antes/después de cada herramienta + copia por archivo modificado
- **Descripción**: Comparar `lstat` en la lista de archivos al ejecutar cada herramienta y respaldar solo archivos tocados por Brisa.
- **Ventajas**: Simplicidad máxima y cero descriptores de watcher abiertos.
- **Desventajas / Riesgos**: No detecta ediciones externas del usuario en tiempo real ni habilita reactividad instantánea en reposo.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| Seguridad y Privacidad | 25% | Cero alteración `.git`, chequeos *parse-only*, aislamiento | 5.0 | 4.0 | 4.0 |
| Presupuestos Rust / Rendimiento | 25% | Latencia de snapshot, impacto binario, `0%` idle CPU | 4.0 | 2.0 | 3.0 |
| Eficiencia de Tokens | 25% | Precisión de *stale reads* y notas acotadas (`<= 6 KB`) | 5.0 | 3.0 | 2.0 |
| Simplicidad (1 Dev + Agentes) | 25% | Robustez ante crashes, portabilidad Linux/Win y pocos edge cases | 4.0 | 3.0 | 4.0 |
| **Total Ponderado** | **100%** | **Sobre 5.00** | **4.50** | **3.00** | **3.25** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Arquitectura definida en `brisa-core`**:
  - **Bus de eventos y *Change Observer* (`OPT-010`)**: `EventEnvelope` con secuencia monotónica `AtomicU64`, `MAX_EVENT_DEPTH = 4`, *debounce* `200 ms`, supresión de eco propio (*Write Ledger*) y `NoteBatcher` priorizado (`P0..P3`) acotado a `6144` bytes UTF-8. `notify` (`inotify` Linux / `ReadDirectoryChangesW` Windows / extensible `FSEvents`) con filtrado temprano y fallback explícito `DegradedLstat` bajo demanda sin *polling* (`0%` idle CPU).
  - **Chequeos sintácticos *parse-only* (`RNF-009`, `OPT-011`)**: máximo `4` chequeos / `10 s` por respuesta del modelo (timeout `2.5 s`, límites `RLIMIT_AS`/Job Object, kill `PGID`/`Job Object`), reporte solo en transiciones `Ok <-> Error`, subproceso aislado (`env_clear()` sin API keys, `current_dir` temporal vacío), parser JSON nativo en Rust y allowlist estricta pasando contenido por `stdin` + `--` para evitar configs locales (`rustfmt --emit stdout`, `python3 -I -B -S`, `node --check`, `clang/gcc -fsyntax-only` con includes restringidos, `gofmt -e`, `sh/bash -n`, PowerShell `-NoProfile -NonInteractive` con `Parser::ParseFile` vía env/stdin).
  - **Sesiones JSONL *append-only* y `sessions.idx` (`DP-002`, `RNF-012`)**: `schema_version`, CRC32 por registro, recuperación de cola truncada (`set_len` al último offset válido) y reemplazo atómico de `sessions.idx` (`FileLock` + `write-temp` + `fsync` + `rename`/`MoveFileExW`) en `<brisa_data_dir>` con permisos `0600`/DACL NTFS y redacción previa `DP-013`.
  - **Almacén CAS `/undo`/`/redo`/`/restore` (`DP-006`, `DP-008`, `OPT-013`)**: contenido SHA-256 en `<brisa_data_dir>/projects/<repo-hash>/undo/` (`<repo-hash>` sobre ruta canonicalizada, permisos `0700`/`0600` o DACL NTFS), cero `.brisa/` y cero mutación `.git`; cuotas `30 días`, `5 GB` global, `1 GB` proyecto, mínimo `10` turnos, exclusión con aviso `> 25 MB`, GC incremental `<= 10 ms/ciclo`, defensa anti-TOCTOU (`O_NOFOLLOW`/`openat` o `cap-std`, `write-temp + rename` en directorio padre validado, sin `setuid`/`setgid`) y bloqueo de *symlinks* externos y *path traversal*.
- **Alcance de la PoC**: Ejecutar ciclo completo edición → chequeo *parse-only* → modificación externa (*stale read*) → `/undo` → `/redo` sobre repo con cambios sin commitear, más truncado simulado de sesión JSONL, fallo simulado `ENOSPC` de watcher, exclusión `26 MB` y bloqueo de *path traversal*/*symlink*.
- **Criterio de éxito de la PoC**: Restauración bit-a-bit manteniendo `sha256(.git/index)` y `git status --porcelain` idénticos, `0%` CPU en reposo y recuperación de sesión sin pérdida de turnos previos.
- **Evidencia adjunta / notas**: **Verificada empíricamente (`2026-12-29`, `rustc 1.101.0`, `brisa-poc --poc-feedback`)**: `POC_FEEDBACK_OK: watcher=true parse_only=true tail_recovery=5 cas_undo=true git_untouched=true` (`notify`/`inotify` en tiempo real, `sh -n` por `stdin` con `env_clear()`, recuperación de cola JSONL truncada a 5 registros, `sessions.idx` atómico, CAS `/undo` `0700`/`0600`, bloqueo `../../` y `sha256(.git/index)` + `git status` idénticos).

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: **Alternativa A** — Bus de eventos tipado + `notify` con fallback explícito + chequeos *parse-only* acotados + sesiones JSONL/CRC32 + almacén CAS `/undo` en `<brisa_data_dir>` (`4.50 / 5.00`).
- **Justificación**: Cumple simultáneamente `0%` CPU en reposo (`OPT-004`), detección en tiempo real de *stale reads* (`OPT-010`), cero mutación de `.git` o `.brisa/` (`DP-006`, `OPT-013`) y portabilidad nativa Linux/Windows (`DP-001`).
- **Borrador emitido**: [ADR-004](../adrs/ADR-004-feedback-determinista-watchers-y-undo.md) (`Estado: Propuesto`).

## 8. Checklist de Cierre (DoD del Spike)

- [x] Al menos 3 alternativas evaluadas.
- [x] Tabla ponderada completada (`4.50 / 5.00` para Alt. A).
- [x] PoC ejecutada empíricamente en Linux tras instalar `rustup` verificando integridad intacta de `.git` (`git_untouched=true`; Windows en CI `KB-010`).
- [x] Borrador de `ADR-004` redactado usando la [plantilla de ADR](../plantillas/plantilla-adr.md).
- [x] Aprobación humana registrada antes de mover a `Hecho`.
