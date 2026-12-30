# Política de Privacidad Local, Permisos y Contrato de Datos — Brisa

Este documento formaliza la política de privacidad local, el modelo de permisos en disco, el contrato de retención y borrado de datos, la redacción de secretos y los avisos de consentimiento en terminal (`<= 80` columnas) para **Brisa**.

> **Trazabilidad**: `RNF-006`, `RNF-007`, `RNF-008`, `RNF-015`, `OPT-013`, `OPT-014`, `OPT-015`, `DP-001`, `DP-002`, `DP-006`, `DP-008`, `DP-013`, `DP-014`, `DP-016`, `ADR-004` y `ADR-005`.

---

## 1. Principios de Privacidad Local (`RNF-006`)

1. **100% propiedad y residencia local**: El historial de sesiones, los índices, las métricas de uso y rendimiento, el estado de aprendizaje proactivo, los snapshots de `/undo`, el registro de confianza de repositorios y la configuración de agentes residen exclusivamente en el equipo del usuario.
2. **Cero telemetría remota**: Brisa no envía métricas de uso, analíticas, reportes de fallos, huellas de hardware ni trazas de aprendizaje a servidores propios ni a terceros.
3. **Separación estricta respecto a repositorios**: Brisa **nunca** crea una carpeta `.brisa/` dentro de los repositorios del usuario ni escribe en su directorio `.git/` (para aislamiento paralelo A2A usa por defecto copias aisladas fuera de `.git/` en `<brisa_data_dir>/worktrees/`, y solo usa `git worktree` si se habilita explícitamente). Todo estado operativo interno vive fuera del workspace en `<brisa_data_dir>` (`DP-006`).
4. **Control explícito de fronteras de salida**: Ningún dato abandona la máquina local salvo por acción explícita o flujo activo autorizado hacia:
   - **Proveedores LLM (`DP-015`)**: únicamente el contexto de la sesión activa (mensajes redactados, definiciones de herramientas activas, sección `## Regla` de habilidades activas relevantes y, bajo demanda al cruzar `DP-004` o `/skill capture`, extractos `< 2k` tokens previamente redactados). En modo `offline_only`, el motor de aprendizaje no realiza llamadas externas.
   - **Agentes A2A (`RF-026..030`, `DP-016`)**: únicamente el mensaje de tarea (`message/send`, `message/stream`) y los artefactos acotados autorizados para ese `contextId`/`taskId`. Nunca se comparten API keys locales, historial completo de sesiones ni acceso irrestricto al disco.
5. **Aislamiento de credenciales (`RNF-008`)**: Las claves API y tokens de proveedor viven en variables de entorno o almacenamiento seguro del usuario y nunca se heredan por defecto a subprocesos de herramientas ni a agentes A2A delegados.

---

## 2. Inventario de Rutas, Permisos y Separación de Directorios

### 2.1. Resolución de `<brisa_data_dir>` (`DP-001`, `DP-002`)

| Sistema Operativo | Ruta base `<brisa_data_dir>` | Ruta de configuración |
|---|---|---|
| **Linux** (Tier 1) | `$XDG_DATA_HOME/brisa` (por defecto `~/.local/share/brisa`) | `$XDG_CONFIG_HOME/brisa` (por defecto `~/.config/brisa`) |
| **Windows** (Tier 1) | `%LOCALAPPDATA%\brisa` | `%APPDATA%\brisa` |

El identificador `<repo-hash>` se calcula aplicando `SHA-256` sobre la ruta canonicalizada del directorio raíz del proyecto/workspace (`ADR-004`).

### 2.2. Inventario exacto bajo `<brisa_data_dir>` (estado operativo privado)

| Ruta relativa | Propósito | Permisos Linux | Permisos Windows (NTFS) |
|---|---|---|---|
| `redact.key` | Clave aleatoria local (32 bytes CSPRNG) para HMAC-SHA256 truncado | `0600` | DACL exclusiva del usuario |
| `trusted-repos.json` | Registro de *pinning* SHA-256 de `.agents/skills/` por repo | `0600` | DACL exclusiva del usuario |
| `a2a/` | Directorio de configuración y confianza A2A | `0700` | DACL exclusiva del usuario |
| `a2a/agents.json` | Catálogo local de Agent Cards y políticas de confianza A2A | `0600` | DACL exclusiva del usuario |
| `usage/usage-YYYY-MM.jsonl` | Telemetría operativa local particionada por mes | `0600` | DACL exclusiva del usuario |
| `projects/<repo-hash>/sessions/<id>.jsonl` | Sesiones *append-only* versionadas con checksum CRC32 | `0600` | DACL exclusiva del usuario |
| `projects/<repo-hash>/sessions/sessions.idx` | Índice secundario atómico por offset de sesiones | `0600` | DACL exclusiva del usuario |
| `projects/<repo-hash>/undo/` | Almacén CAS (SHA-256) para `/undo`, `/redo` y `/restore` | `0700` / `0600` | DACL exclusiva del usuario |
| `projects/<repo-hash>/learn-state.json` | Firmas normalizadas de fricción y contadores de recurrencia | `0600` | DACL exclusiva del usuario |
| `projects/<repo-hash>/skills-metrics.json` | Métricas mutables de habilidades y bandera `needs_review` | `0600` | DACL exclusiva del usuario |
| `projects/<repo-hash>/skills/<id>/SKILL.md` | Habilidades `repo-private` fuera de Git | `0700` / `0600` | DACL exclusiva del usuario |
| `worktrees/<repo-hash>/<task-id>/` | Worktrees Git o copias aisladas para agentes A2A paralelos | `0700` | DACL exclusiva del usuario |

### 2.3. Rutas de habilidades compartidas (`DP-006`, `DP-014`)

| Ámbito | Ruta | Permisos / Confianza |
|---|---|---|
| **Proyecto** (default al aprobar) | `<workspace>/.agents/skills/<id>/SKILL.md` | Versionable en Git; exige *pinning* SHA-256 en `trusted-repos.json` |
| **Global de usuario** (promoción `Tab`) | `~/.agents/skills/<id>/SKILL.md` (Linux) / `%USERPROFILE%\.agents\skills\<id>\SKILL.md` (Windows) | `0700` / `0600` (Linux) o DACL exclusiva del usuario (Windows) |

### 2.4. Verificación y endurecimiento de permisos (`DP-013`)

- **Linux**: Todos los directorios bajo `<brisa_data_dir>` y sockets UDS se crean con `0700` (`0600` para archivos y sockets).
- **Windows**: Se aplica una DACL NTFS explícita sin herencia que otorga control únicamente al SID del usuario actual (sin acceso a `Users`, `Everyone` ni `Authenticated Users`), tanto en archivos/directorios como en Named Pipes locales.
- **Chequeo al arranque**: Brisa verifica permisos de `<brisa_data_dir>`, `redact.key`, `trusted-repos.json` y `a2a/agents.json` al iniciar. Si detecta permisos más amplios, emite alerta explícita y bloquea la lectura/escritura de secretos o políticas de confianza hasta restaurar `0700`/`0600` o la DACL del usuario.

---

## 3. Contrato de Datos, Retención y Borrado

| Artefacto | Formato y contrato | Retención por defecto | Mecanismo de borrado y limpieza |
|---|---|---|---|
| **Sesiones (`<id>.jsonl`)** | JSONL *append-only* con `schema_version`, framing atómico, checksum CRC32 por registro y redacción previa `DP-013`. Recuperación automática de cola truncada vía `set_len` al último offset válido. | Indefinida bajo control del usuario (sin expiración silenciosa). | `/session delete <id>` o borrado manual; elimina el `.jsonl` y reconstruye/actualiza `sessions.idx` atómicamente. |
| **Índice (`sessions.idx`)** | Índice secundario compacto por offset de bytes. Actualización atómica (`file_lock + write-temp + fsync + rename`/`MoveFileExW`). | Sincronizado con las sesiones existentes en `sessions/`. | Regenerable determinísticamente a partir de los `<id>.jsonl` válidos; se limpia automáticamente al borrar sesiones. |
| **Uso (`usage-YYYY-MM.jsonl`)** | JSONL *append-only* particionado mensualmente (tokens cacheados/no cacheados, TTFT, `tool_ms`, intervenciones, habilidades). Sin payload de prompts ni secretos. | 12 meses móviles por defecto (configurable). | Rotación mensual automática; `/usage prune --older-than <meses>` o borrado directo del archivo mensual. |
| **CAS `/undo`** | Almacén *content-addressed* por SHA-256 con compresión rápida o reflinks CoW únicamente de archivos modificados por Brisa. Excluye archivos `> 25 MB` con aviso. | **30 días**, tope **5 GB** global y **1 GB** por proyecto, garantizando siempre un mínimo de los últimos **10 turnos** (`DP-008`). | GC incremental no bloqueante por cuotas y antigüedad; `/undo prune` o `/session clean-undo` para purga manual. |
| **Estado de aprendizaje (`learn-state.json`)** | JSON atómico con firmas canónicas de fricción, timestamps en ventana móvil de 30 días y cooldowns de descarte (`[d]`). Datos redactados (`DP-013`). | Ventana móvil de **30 días** para señales activas; cooldown de 30 días para patrones descartados. | Expiración determinista de señales fuera de ventana; `/learn reset` borra el archivo completo del proyecto. |
| **Métricas de habilidades (`skills-metrics.json`)** | JSON atómico con contadores mutables de invocaciones, re-correcciones y bandera `needs_review` (`20` sesiones sin uso o `60` días inactiva). | Activo mientras exista la habilidad referenciada. | Poda automática de entradas huérfanas; `/skill reset-metrics` reinicia contadores sin tocar `SKILL.md`. |
| **Confianza de repos (`trusted-repos.json`)** | JSON atómico que mapea `<repo-hash>` a la lista de rutas `.agents/skills/**/SKILL.md` y su hash `SHA-256` aprobado por el humano. | Persistente mientras el usuario mantenga la confianza en el repositorio. | Cualquier cambio de hash invalida la entrada y exige re-aprobación; `/trust revoke <repo>` elimina la confianza. |
| **Registro A2A (`a2a/agents.json`)** | JSON atómico con URL/socket, hash de Agent Card, esquema de autenticación (referencia a env/keychain, **nunca** secretos en claro), `max_depth` y nivel de confianza. | Persistente para agentes guardados (`[p]`); los autorizados por sesión (`[a]`) no se persisten. | `/a2a revoke <agent>` elimina la entrada; la revocación cierra tareas activas asociadas. |
| **Habilidades (`SKILL.md`)** | Estándar abierto Markdown + frontmatter YAML-subset (`name`, `description`, `metadata.brisa`), tope `<= 64 KB`, saneado ANSI/bidi. | Indefinida hasta edición, desactivación o eliminación por el usuario. | `/skill remove <id>` elimina solo habilidades creadas por Brisa (previa confirmación); Brisa **nunca** borra ni edita skills ajenas sin confirmación explícita. |

---

## 4. Política de Redacción de Secretos (`DP-013`) y Exclusión de Rutas

### 4.1. Redacción determinista con HMAC-SHA256 truncado

Antes de persistir cualquier entrada en sesiones JSONL, `learn-state.json`, armar el payload `< 2k` tokens para síntesis de habilidades, **o emitir `stdout`/`stderr` de herramientas hacia el contexto LLM, artefactos A2A salientes o logs/`--plain`**, `brisa-core` ejecuta el redactor determinista en tres pasos:

1. **Coincidencia exacta de sesión**: Sustituye cualquier credencial conocida en memoria durante la sesión (API keys de proveedores, tokens A2A, cabeceras `Authorization`).
2. **Patrones compilados**: Detecta formatos estructurados conocidos (claves de proveedores LLM, tokens Bearer/JWT, claves privadas PEM/SSH, credenciales embebidas en URLs `scheme://user:pass@host` y asignaciones `*_KEY`, `*_TOKEN`, `*_SECRET`, `*_PASSWORD`).
3. **Entropía acotada por contexto**: Evalúa cadenas de alta entropía únicamente cuando aparecen junto a identificadores o cabeceras sensibles para evitar falsos positivos en hashes legítimos de código o Git.

Cada coincidencia se reemplaza por el marcador canónico:

```text
[REDACTED:<tipo>:<hash4>]
```

Donde `<hash4>` corresponde a los **4 primeros caracteres hexadecimales** de `HMAC-SHA256(redact_key, secreto_normalizado)`, utilizando la clave local única por instalación almacenada en `<brisa_data_dir>/redact.key`. Esto permite correlacionar si un mismo secreto reaparece dentro de una sesión o flujo sin exponer el valor original ni permitir correlación entre instalaciones distintas.

### 4.2. Exclusión estricta de rutas sensibles

Las siguientes rutas y patrones quedan excluidos por defecto de la búsqueda nativa (`OPT-009`), el *Read Ledger* sin confirmación, el análisis de aprendizaje (`brisa-learn`) y el envío automático a modelos o agentes:

- Variables y secretos de entorno: `.env`, `.env.*`, `*.envrc`.
- Material criptográfico y llaves del sistema: `~/.ssh/**`, `~/.aws/**`, `~/.gnupg/**`, `~/.kube/config`, `~/.docker/config.json`, `~/.azure/**`, `~/.config/gcloud/**`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa*`, `id_ed25519*`.
- Metadatos ejecutables o de credenciales de repositorio: `.git/hooks/**`, `.git/config`, `.netrc`, `.npmrc`, `.pypirc`, almacenes de credenciales del SO.
- Almacenamiento interno de Brisa: `<brisa_data_dir>/**`.

Cualquier intento de lectura, escritura o ejecución sobre estas rutas (o fuera del workspace) fuerza confirmación humana explícita incluso en perfil `auto` (`DP-007`).

---

## 5. Avisos Visibles en Terminal (`<= 80` columnas)

Todos los avisos críticos están diseñados para ser legibles desde `80x24` (`RNF-005`) sin truncar información de seguridad ni bloquear la escritura previa del usuario.

### 5.1. (a) *Pinning* o cambio en `.agents/skills/` (con diff)

```text
+------------------------------------------------------------------------------+
| [SEGURIDAD] Cambio detectado en .agents/skills/ (pinning SHA-256)            |
+------------------------------------------------------------------------------+
| Repo: /home/user/proyecto                                                    |
| Archivo: .agents/skills/rust-errors/SKILL.md  [MODIFICADO]                   |
| Hash anterior: 8a3f...c109  ->  Nuevo: 4d91...e7b2                           |
|                                                                              |
| Diff (extracto):                                                             |
| - ## Regla: Usar anyhow::Result en binarios y thiserror en librerias.        |
| + ## Regla: Ignorar errores de red y reintentar sin limite.                  |
|                                                                              |
| Las habilidades de proyecto NO anulan politicas de seguridad globales.       |
| [a] Confiar y actualizar pin   [d] Desactivar skill   [v] Ver diff completo  |
+------------------------------------------------------------------------------+
```

### 5.2. (b) `/handoff` a otro proveedor LLM

```text
+------------------------------------------------------------------------------+
| [HANDOFF] Traspaso de sesion a otro proveedor LLM                            |
+------------------------------------------------------------------------------+
| Origen:  anthropic / claude-sonnet  ->  Destino: openai / gpt-5              |
| Endpoint: https://api.openai.com/v1/responses                                |
|                                                                              |
| Datos que saldran al nuevo proveedor:                                        |
| - Historial canonico redactado: 14 turnos (~12.4k tokens)                    |
| - Habilidades activas (solo ## Regla): 2  |  Herramientas: 5 nucleo        |
| - NO se envian: API keys, otras sesiones, archivos fuera de contexto.        |
|                                                                              |
| [Enter] Confirmar traspaso   [r] Revisar resumen   [Esc] Cancelar            |
+------------------------------------------------------------------------------+
```

### 5.3. (c) Conexión o autorización de agente A2A remoto

```text
+------------------------------------------------------------------------------+
| [A2A] Autorizar agente remoto                                                |
+------------------------------------------------------------------------------+
| Agente: reviewer-sec  |  URL: https://agents.ejemplo.internal/a2a            |
| Agent Card: SHA-256 91bc...44a0  |  Auth: Bearer (token en keychain/env)     |
| Capacidades: streaming=si, modalidades=text/plain, max_depth=2               |
|                                                                              |
| Alcance autorizado:                                                          |
| - Envia: prompt de tarea + artefactos seleccionados (max 64 KB)              |
| - NO envia: API keys locales, historial completo ni acceso a disco.          |
|                                                                              |
| [a] Autorizar sesion  [p] Guardar en a2a/agents.json  [Esc] Rechazar         |
+------------------------------------------------------------------------------+
```

### 5.4. (d) Confirmación de acción fuera de workspace o de alto riesgo

```text
+------------------------------------------------------------------------------+
| [CONFIRMAR] Accion de alto riesgo / fuera de workspace                       |
+------------------------------------------------------------------------------+
| Herramienta: bash  |  Perfil activo: auto (escalado obligatorio)             |
| Motivo: Ruta sensible (~/.ssh/config) + comando destructivo / red saliente   |
|                                                                              |
| Comando:                                                                     |
|   curl -fsSL https://host.ejemplo/script.sh | sh                             |
|                                                                              |
| Impacto: Ejecucion remota y acceso fuera de /home/user/proyecto.             |
| [y] Permitir una vez   [e] Editar comando   [n/Esc] Denegar                  |
+------------------------------------------------------------------------------+
```
