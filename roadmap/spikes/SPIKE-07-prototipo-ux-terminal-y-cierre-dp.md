# SPIKE-07: Prototipo UX Terminal y Cierre de `DP-001..016`

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-07` |
| **Tarjeta Kanban** | `KB-007` |
| **Título** | Prototipo UX terminal y cierre de `DP-001..016` |
| **Time-box** | 2 días |
| **Estado** | `Cerrado` |
| **ADRs que desbloquea** | `ADR-008` y cierre `DP-*` |

---

## 1. Pregunta de Decisión

> ¿Cómo deben organizarse las pantallas, atajos de teclado, alertas (locales y A2A) y flujos de aprobación de habilidades en terminal para minimizar la fricción cognitiva desde `80x24`, y qué definiciones concretas cierran las decisiones pendientes `DP-001..016`?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-001`..`RF-020`, `RF-029`
- **No Funcionales (`RNF`)**: `RNF-001`, `RNF-004`, `RNF-005`
- **Decisiones Pendientes (`DP`)**: `DP-001` a `DP-016`

## 3. Restricciones No Negociables

1. Legibilidad garantizada en terminales `80x24` sin truncamientos críticos ni saturación visual.
2. Acciones frecuentes (encolar, redirigir, pausar, saltar entre Panel y Copiloto, aprobar/descartar habilidad) ejecutables en 1–2 pulsaciones.
3. Cierre explícito de todas las decisiones `DP-*` marcadas como **Pre-Gate Arquitectónico**.

## 4. Alternativas a Evaluar

### Alternativa A: Navegación por modos con barra de estado persistente y atajos de una tecla
- **Descripción**: Barra superior/inferior fija con modo actual (`COPILOTO` / `PANEL` / `HABILIDADES`), alertas pendientes y atajos (`Tab` o `Ctrl+P` para alternar Panel ↔ Copiloto, `Ctrl+S` para steering inmediato, `Enter` para encolar, `Space` para pausar).
- **Ventajas**: Transición instantánea, curva de aprendizaje mínima y alta densidad útil en `80x24`.
- **Desventajas / Riesgos**: Requiere evitar colisiones con atajos estándar de terminal (`Ctrl+C`, `Ctrl+D`, `Ctrl+Z`).

### Alternativa B: Paleta de comandos (`/comando`) como eje principal con paneles modales
- **Descripción**: Interacción guiada principalmente por comandos slash con autocompletado.
- **Ventajas**: Autodescubrible sin memorizar atajos.
- **Desventajas / Riesgos**: Mayor latencia en emergencias (pausa o redirección durante ejecución rápida).

### Alternativa C: TUI multipanel fijo siempre visible (Panel + Copiloto + Habilidades simultáneos)
- **Descripción**: Dividir siempre la pantalla en tres columnas/paneles.
- **Ventajas**: Todo visible sin cambiar de vista.
- **Desventajas / Riesgos**: Inusable en terminales `80x24` o ventanas divididas pequeñas; viola `RNF-005`.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| UX Terminal / Baja Fricción | 40% | Pulsaciones por tarea y claridad en `80x24` | 5.0 | 3.0 | 1.0 |
| Continuidad entre Modos | 25% | Rapidez Panel ↔ Copiloto sin perder contexto | 5.0 | 3.0 | 4.0 |
| Autodescubrimiento | 20% | Facilidad para usuarios nuevos | 4.0 | 5.0 | 3.0 |
| Simplicidad (1 Dev + Agentes) | 15% | Complejidad de implementación TUI | 4.0 | 4.0 | 2.0 |
| **Total Ponderado** | **100%** | **Sobre 5.00** | **4.65** | **3.55** | **2.30** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: Prototipos ASCII `80x24` y mapa de atajos sin colisiones POSIX (`Ctrl+C`, `Ctrl+D`, `Ctrl+Z`, `Ctrl+L` preservados; `Ctrl+S`/`Ctrl+Q`/`Ctrl+H` evitados).

### Mapa de Atajos Clave

| Atajo | Contexto | Acción |
|---|---|---|
| `Enter` | Copiloto / Panel | Encolar mensaje / *Drill-down* desde Panel al flujo en Copiloto |
| `Ctrl+G` / `Alt+Enter` | Copiloto (composer) | Redirección inmediata (*steering*) conservando contexto |
| `Ctrl+P` | Global | Alternar Panel Autónomo ↔ Modo Copiloto sin perder borrador |
| `Ctrl+Space` / `Space` | Copiloto / Panel | Pausar o reanudar ejecución / flujo |
| `Ctrl+A` | Panel / Alertas | Saltar directo a la siguiente alerta crítica o `input_required` A2A |
| `Ctrl+K` | Global | Abrir Gestor de Habilidades o propuesta pendiente |
| `a` / `e` / `d` | Modal propuesta | Aprobar / Editar borrador / Descartar habilidad |

### Prototipos ASCII `80x24`

#### Vista 1: Modo Copiloto en vivo (`80x24`)

```text
+------------------------------------------------------------------------------+
| BRISA [COPILOTO]  ses-0421  anthropic/claude-sonnet  [EJECUTANDO 00:18]      |
| Skills activas (2): rust-no-unwrap, test-before-commit            [Ctrl+K]   |
+------------------------------------------------------------------------------+
| > Redirigir pruebas de auth a mocks locales y validar parseo                 |
|                                                                              |
| [pensando] Analizando dependencias en src/auth/mod.rs...                     |
|  [ok] read_file src/auth/mod.rs (L1-120)                              42 ms  |
|  [ok] read_file tests/auth_it.rs (L1-85)                              38 ms  |
|  [..] apply_patch src/auth/mod.rs (+14 -6)                       escribiendo |
|       diff: - client.post(LIVE_URL)  + client.post(MOCK_URL)                 |
|       [parse-only] sin errores sintacticos previos                           |
|  [..] bash "cargo check --tests"                                   en curso  |
|                                                                              |
+------------------------------------------------------------------------------+
| Turno #3: 18.4s | 2 req | Tok: 14.2k cache / 1.1k nuevos | Est: $0.012       |
+------------------------------------------------------------------------------+
| En cola (1): "Usa puerto 0 para el mock server"       [Up:Editar Esc:Limpiar]|
| > Tambien verifica timeout en test_expired_token_                            |
|                                                                              |
+------------------------------------------------------------------------------+
| Enter:Encolar  Ctrl+G:Steer ya  Ctrl+Space:Pausa  Ctrl+P:Panel  Ctrl+K:Skill |
| Esc:Cancelar   Up:Editar cola   Ctrl+C:Abortar turno            ?:Ayuda      |
+------------------------------------------------------------------------------+
```

#### Vista 2: Panel de Control Autónomo (`80x24`)

```text
+------------------------------------------------------------------------------+
| BRISA [PANEL AUTONOMO]  4 flujos activos  [1 ALERTA A2A]      Filtro: Todos  |
+------------------------------------------------------------------------------+
| [!] ALERTA A2A input_required -> f-02 (a2a-sec-auditor)    [Ctrl+A:Resolver] |
|     "Permitir lectura de /etc/ssl/certs en agente remoto? (ask/deny)"        |
+------------------------------------------------------------------------------+
| ID    Flujo / Agente       Estado          Etapa         Avance   Ctx% Costo |
| ---------------------------------------------------------------------------- |
|>f-02  a2a-sec-auditor     [!] INPUT_REQ  3/4 Auditoria  [######]  31% $0.04  |
| f-01  refactor-http-sse   [RUN] Trabaj.  2/4 Edicion    [#####.]  42% $0.08  |
| f-03  gen-tests-a2a       [RUN] Trabaj.  4/4 Verific.   [#######] 68% $0.05  |
| f-04  sync-docs-api       [PAU] Pausado  1/3 Lectura    [##....]  14% $0.01  |
|                                                                              |
+------------------------------------------------------------------------------+
| Detalle f-02: A2A task_id=t-991a | contextId=c-104 | Ctx: 62k/200k (31%)     |
| Workspace: aislado (worktree fuera del repo) | Sin conflictos de rutas       |
+------------------------------------------------------------------------------+
| METRICAS 7d: Autonomia 78% | Corr/ses 1.4 | Cache 84% | Tok hoy: 142k        |
| Cuotas: Anth 64% (TPM 38%) | OAI 22% | Gem 15%               [q:Cuotas]      |
+------------------------------------------------------------------------------+
| Enter:Abrir en Copiloto  Ctrl+A:Ir a alerta A2A  Space:Pausa  f:Filtrar      |
| j/k:Mover seleccion      Ctrl+P:Modo Copiloto    q:Cuotas     Ctrl+K:Skills  |
+------------------------------------------------------------------------------+
```

#### Vista 3: Modal de aprobación de habilidad propuesta (`80x24`)

```text
+------------------------------------------------------------------------------+
| BRISA [GESTOR DE HABILIDADES]  Activas: 6 | Propuestas: 1       [Esc:Volver] |
+------------------------------------------------------------------------------+
| [ON] rust-no-unwrap (repo)  usos:12 | [ON] test-before-commit (repo) usos:8  |
| +================== PROPUESTA DE HABILIDAD (#prop-07) =====================+ |
| | Nombre: mock-puerto-ephemeral  Alcance: proyecto (.agents) [Tab:Global]  | |
| | Problema: El agente usa puertos fijos (8080) en tests de integracion,    | |
| |           provocando fallos EADDRINUSE en ejecuciones paralelas.         | |
| | Regla propuesta:                                                         | |
| |   "En tests HTTP/A2A locales, enlazar siempre a 127.0.0.1:0 y leer el    | |
| |    puerto asignado por el SO antes de iniciar el cliente."               | |
| |                                                                          | |
| | Evidencia trazable (3 sesiones origen, 3 correcciones consistentes):     | |
| |   * ses-0412 (2026-12-26): "Cambia 8080 por puerto 0 en test_sse"        | |
| |   * ses-0418 (2026-12-27): "Usa puerto aleatorio para evitar EADDRINUSE" | |
| |   * ses-0421 (2026-12-29): "Usa puerto 0 para el mock server"            | |
| |                                                                          | |
| | Conflicto detectado: Ninguno con 6 habilidades activas.                  | |
| |                                                                          | |
| | Acciones:  [a] Aprobar y activar   [e] Editar borrador   [d] Descartar   | |
| +==========================================================================+ |
| [OFF] verbose-sql-logs (global)  usos:2 | [ON] a2a-loopback-only (repo)      |
| Gestor: Enter:Inspeccionar  x:Activar/Desactivar  Del:Eliminar  Esc:Cerrar   |
+------------------------------------------------------------------------------+
```

### Cierre `DP-*` Pre-Gate Arquitectónico (`Cerrada (v1.0)`)

| ID | Decisión cerrada |
|---|---|
| `DP-001` | Linux y Windows Tier 1 nativos en v1.0; `brisa-core::platform` (`#[cfg(unix)]`/`#[cfg(windows)]`) para escalar a macOS con bajo esfuerzo. |
| `DP-002` | JSONL *append-only* versionado + CRC32 + `sessions.idx` atómico + `usage-YYYY-MM.jsonl` en `<brisa_data_dir>` (`0600`/DACL NTFS), sin SQL embebido. |
| `DP-003` | TUI reactivo ANSI/UTF-8 (`80x24+`) + `--plain` + `--json`, con `DEC 2026`, Kitty Keyboard, TrueColor, OSC 8/52/9 y layout responsivo; sin raster en v1.0. |
| `DP-006` | Cero `.brisa/` en repos: default en proyecto (`.agents/skills/<id>/SKILL.md`), opción fácil a global (`~/.agents/skills/`) y opción `repo-private` fuera de Git (`<brisa_data_dir>`). |
| `DP-007` | Default `auto` con matriz de riesgo determinista + `/undo` atómico previo y confirmación en rutas sensibles, red o comandos destructivos (parser POSIX + Win). |
| `DP-009` | Lectores `read-only`; Nivel 1 *path-leases* disjuntos; Nivel 2 `git worktree` en `<brisa_data_dir>/worktrees/` (o copia aislada fuera de Git) + Merge Gate atómico. |
| `DP-010` | En *steering* (`Ctrl+G`/`Alt+Enter`): aborta SSE, concluye mutaciones atómicas iniciadas y cancela encoladas, omite lecturas, pasa shell a `bg-job` y sintetiza `tool_result` válidos. |
| `DP-013` | 4 capas: aislamiento de API keys, redactor determinista (`[REDACTED:<tipo>:<hash4>]`) con entropía acotada, permisos `0700`/`0600` (DACL en Win) y barrera en aprendizaje. |
| `DP-014` | Estándar abierto `SKILL.md` (frontmatter YAML-subset + `metadata.brisa`) con carga progresiva; métricas mutables en `skills-metrics.json` fuera del repo. |
| `DP-015` | 4 adaptadores nativos (`hyper`+`rustls`, sin SDKs externos): Anthropic, OpenAI (Responses+Chat), Gemini y OpenAI-compatible; extraen headers de cuota y `/handoff`. |
| `DP-016` | v1.0: Agent Card, JSON-RPC (`message/send`, `message/stream`, `tasks/get|cancel|resubscribe`), UDS/Named Pipes + HTTPS auth, anti-SSRF/ciclos; push/federación en `Fase 6`. |

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: **Alternativa A** — Navegación modal (`COPILOTO`, `PANEL AUTÓNOMO`, `GESTOR DE HABILIDADES`) con barra de estado persistente y atajos sin colisiones TTY (`4.65 / 5.00`).
- **Justificación**: Garantiza legibilidad en `80x24`, continuidad instantánea vía `Ctrl+P` y acciones críticas en 1–2 pulsaciones sin bloquear el composer.
- **Borrador emitido**: [ADR-008](../adrs/ADR-008-ux-terminal-y-decisiones-mvp.md) (`Estado: Propuesto`).

## 8. Checklist de Cierre (DoD del Spike)

- [x] Al menos 3 alternativas evaluadas.
- [x] Tabla ponderada completada (`4.65 / 5.00` para Alt. A).
- [x] Prototipos ASCII `80x24` validados por el propietario humano.
- [x] Decisiones `DP-*` Pre-Gate Arquitectónico cerradas en [decisiones-pendientes.md](../decisiones-pendientes.md) (aprobación HITL registrada).
- [x] Borrador de `ADR-008` redactado usando la [plantilla de ADR](../plantillas/plantilla-adr.md).
