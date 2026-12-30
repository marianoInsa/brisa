# Especificación de Requisitos y Presupuestos de Ingeniería — Brisa

Este documento formaliza la visión de alto nivel definida en [PLAN.md](../PLAN.md) en identificadores trazables (`RF-*`, `RNF-*`, `OPT-*`, `CA-*`) e incorpora soporte multi-proveedor LLM, coordinación multi-agente mediante protocolo **A2A (Agent2Agent v1.0+)** y presupuestos estrictos de rendimiento en **Rust**.

> [PLAN.md](../PLAN.md) permanece inmutable como documento fundacional; toda trazabilidad en el roadmap Kanban apunta a los identificadores definidos aquí.

---

## 1. Requisitos Funcionales (`RF-001` a `RF-041`)

### 1.1. Pilar 1 — Colaboración en Tiempo Real (Modo Copiloto)
| ID | Prioridad | Descripción |
|---|---|---|
| `RF-001` | `P0` | Visibilidad en vivo del estado del agente, pasos activos y uso de herramientas en ejecución. |
| `RF-002` | `P0` | Visualización incremental de razonamiento/decisiones y progreso de escritura de archivos o comandos. |
| `RF-003` | `P0` | Resumen al cierre de cada turno con tiempo transcurrido, solicitudes realizadas, tokens cacheados/no cacheados y costo estimado. |
| `RF-004` | `P0` | Cola de mensajes mientras el agente ejecuta, entregando nuevas indicaciones al concluir el lote actual de herramientas. |
| `RF-005` | `P0` | Redirección inmediata (*steering*) sin reiniciar ni perder el contexto previo, conservando procesos largos en segundo plano. |
| `RF-006` | `P0` | Recuperación y edición de mensajes encolados antes de su envío, junto con cancelación limpia (`Esc` / `Ctrl-C`). |
| `RF-007` | `P0` | Pausa explícita de una ejecución en curso con estado inspeccionable por el usuario. |
| `RF-008` | `P0` | Ajuste manual de un paso o definición específica y reanudación exacta del flujo desde ese punto. |
| `RF-041` | `P0` | Transparencia continua de progreso mediante checklist vivo obligatorio (`update_steps`), enforcement `Strict` (Autónomo + HDD `Estándar`/`Profundo`) y `Advisory` (Copiloto `Rápido` con `/steps strict`), persistencia *append-only* y sincronización automática de `FlowRow.progress_pct`. |

### 1.2. Pilar 2 — Motor de Aprendizaje Proactivo (De Fricción a Habilidad)
| ID | Prioridad | Descripción |
|---|---|---|
| `RF-009` | `P0` | Análisis retrospectivo del historial local de sesiones para detectar secuencias de confusión del agente seguidas de corrección humana. |
| `RF-010` | `P0` | Monitoreo continuo de sesiones en curso y futuras para detectar fricciones recurrentes a medida que ocurren. |
| `RF-011` | `P0` | Detección y agrupación de patrones recurrentes diferenciándolos de correcciones puntuales de una sola tarea. |
| `RF-012` | `P0` | Generación de borradores de habilidades reutilizables acompañados de resumen claro del problema y evidencia trazable de sesiones origen. |
| `RF-013` | `P0` | Flujo de aprobación humana explícita (aprobar, editar o descartar); ninguna habilidad puede activarse de forma silenciosa. |
| `RF-014` | `P0` | Gestor centralizado en terminal para listar, inspeccionar, editar, activar, desactivar y eliminar habilidades aprendidas. |
| `RF-015` | `P0` | Indicador transparente en sesión que muestra qué habilidades activas están influyendo en el comportamiento del agente. |

### 1.3. Pilar 3 — Panel de Control Visual en Terminal (Modo Autónomo)
| ID | Prioridad | Descripción |
|---|---|---|
| `RF-016` | `P0` | Vista panorámica en terminal con todos los agentes y flujos autónomos activos, su etapa actual y porcentaje o estado de avance. |
| `RF-017` | `P0` | Filtrado y navegación rápida por teclado entre flujos activos, pausados, bloqueados y finalizados. |
| `RF-018` | `P0` | Detección y resaltado visual de alertas ante bloqueos, dudas, bucles de error o espera de definición humana. |
| `RF-019` | `P0` | Notificaciones discretas en terminal o escritorio ante alertas críticas o finalización de flujos en segundo plano. |
| `RF-020` | `P0` | Acceso directo (*drill-down*) desde cualquier alerta o flujo al Modo Copiloto para intervenir en vivo y retorno al Panel sin perder contexto. |
| `RF-021` | `P0` | Métricas evolutivas de autonomía: tasa de tareas completadas sin intervención, frecuencia de correcciones y efectividad de habilidades. |
| `RF-022` | `P0` | Métricas operativas por sesión, flujo y proveedor: latencia, proporción de tokens cacheados, porcentaje de uso de contexto/tokens, cuotas por proveedor activo, costo estimado y alertas resueltas. |

### 1.4. Base CLI, Sesiones y Multi-Proveedor
| ID | Prioridad | Descripción |
|---|---|---|
| `RF-023` | `P0` | Operación dual: interfaz TUI interactiva completa y modo CLI texto plano (`--plain` / ejecución *one-shot* apta para scripts y pipes). |
| `RF-024` | `P0` | Persistencia local de sesiones con historial consultable, reanudación (`resume`), bifurcación (`fork`) y traspaso (`handoff`). |
| `RF-025` | `P0` | Soporte multi-proveedor de modelos de IA (Anthropic, OpenAI, Google Gemini y endpoints OpenAI-compatible locales o remotos), selección por sesión/agente y `/handoff` entre proveedores conservando contexto. |

### 1.5. Comunicación y Coordinación Multi-Agente vía Protocolo A2A
| ID | Prioridad | Descripción |
|---|---|---|
| `RF-026` | `P0` | Descubrimiento A2A mediante *Agent Cards* (`/.well-known/agent-card.json` y registro local) declarando `supportedInterfaces`, capacidades (`streaming`, modalidades) y esquemas de autenticación. |
| `RF-027` | `P0` | Cliente A2A (JSON-RPC 2.0 + streaming SSE) para delegar tareas (`SendMessage`), seguir el ciclo de vida de `Task` (`submitted`, `working`, `input_required`, `auth_required`, `completed`, `failed`, `canceled`) y recibir `artifacts`. |
| `RF-028` | `P0` | Servidor A2A embebido/opcional para exponer instancias o especialistas de Brisa como agentes interoperables (local vía loopback/Unix socket o remoto autenticado). |
| `RF-029` | `P0` | Integración nativa de estados A2A (`input_required`, `auth_required`, `failed`) con las alertas del Panel Autónomo y resolución directa en Modo Copiloto. |
| `RF-030` | `P0` | Coordinación multi-agente sobre tareas compartidas vía A2A con control de conflictos de workspace y trazabilidad unificada de `contextId`/`taskId` y consumo. |

### 1.6. Modo Copiloto HDD y Fábrica Autónoma Verification-First
| ID | Prioridad | Descripción |
|---|---|---|
| `RF-031` | `P0` | Máquina de estados HDD de 10 estados (`DESCRIBE..DECIDED_NO_BUILD`) con 3 perfiles de riesgo (`Rápido`/`Estándar`/`Profundo`), bloqueo físico de escritura pre-`DEV`, sandbox exploratorio `scratch/`, `spec_hash` inmutable, `INCUBATE` durable, `BACKTRACK` limpio y `DECIDE`. |
| `RF-032` | `P0` | Artefactos HDD estructurados fuera del repo (`DP-017`, esquema de 9 artefactos con cabecera reflexiva de 4 preguntas), Matriz de Decisión tabular anti-sesgo (`05-decision-matrix.json`), ocultamiento de preferencia y Crítico Adversarial en ventana limpia o *cross-model*. |
| `RF-033` | `P0` | Ejecución asíncrona sin tiempos muertos: scouts *read-only* paralelos, pipelining cognitivo acotado (`<= 2` flujos), *Thread-per-Phase* y *Reasoning Sandwich*. |
| `RF-034` | `P0` | Coordinador/Scheduler autónomo no codificador (`mise.json` → `orders-next.json` → validación determinística → `orders.json`), composición dinámica por campo `schedule:` declarativo en `SKILL.md`, adaptadores de *backlog* pluggables (`sync`/`add`/`done`/`edit`), modo adaptativo `Explain`/`Critique` del `explorer`, *router* de *playbooks*, descomposición `1 tarea/bug = 1 rama/PR`, admisión pre-escritura y *fallback* automático de modelo tras `2` fallos en `brisa-llm`. |
| `RF-035` | `P0` | Tablero autónomo de 5 etapas (`Por Planificar` → `En Desarrollo` → `En Verificación` → `Esperando Decisión` → `Integrado`) con compuerta dura *"Sin Verificación, No Hay Merge"* y Tarjeta de Decisión basada en evidencia empírica. |
| `RF-036` | `P0` | Habilidades de Verificación locales (`verify-*` en `SKILL.md` con *pinning* SHA-256) con mapa particionado `references/features/*.md`, comando previo `doctor`, *Proof Bar* (efectos secundarios reales sin `sleep` fijos), `/verify maintain` contra *drift* e invalidación de evidencia por cambio de `HEAD`, orquestando herramientas externas E2E y exploración basada en propiedades/invariantes sin inflar el binario. |
| `RF-037` | `P0` | Escalamiento determinístico de reglas (*ratcheting*) en 3 niveles (purga de malos ejemplos → regla/lint/test determinístico → `SKILL.md` compacto), ciclo de memoria (`reflect`/`ruminate`/`meditate`) e higiene de comentarios hacia reglas estáticas, siempre con aprobación humana explícita (`RF-013`). |
| `RF-038` | `P0` | Turno desatendido opt-in (`auto-land`) protegido por Compuerta *Pre-Flight* (verificación activa con *Proof Bar* + evidencia por `HEAD`, Zonas Protegidas bloqueadas a aprobación humana, protocolo `babysit` sin `rebase`/`force-push`, defensa anti-*prompt-injection* en comentarios de PR, aterrizaje *bottom-up* de stacks, topes de diff/flake/costo/cuotas y cortacircuitos) e interfaz dual de 2 pestañas con jerarquía invertida (`DP-021`). |

### 1.7. Motor TDD Estricto Anti-Trampa (Copiloto y Fábrica Autónoma)
| ID | Prioridad | Descripción |
|---|---|---|
| `RF-039` | `P0` | Motor TDD determinístico en `brisa-core::tdd` con máquina híbrida Typestate/persistible, lista fija de herramientas (`OPT-005`), bloqueo de doble granularidad (archivos/configs/fixtures + spans inline `#[cfg(test)]`), manifest SHA-256 con spill CAS y auto-curación atómica anti-symlink (`O_NOFOLLOW`), runner estructurado `run_tests` con `RedStub` y monotonicidad, gate *parse-only* anti-tautología (`RNF-009`), escape hatch `/tdd amend` y trampolín safe Landlock opcional en Linux (`ADR-011`). |
| `RF-040` | `P0` | TDD Asimétrico *Two-Room* (`test-author` + tests Holdout privados en `<brisa_data_dir>` ejecutados por `verifier`) y compuerta *Mutation-Lite* acotada al diff de `GREEN` en la Fábrica Autónoma (`ADR-010`, `ADR-011`). |

---

## 2. Requisitos No Funcionales (`RNF-001` a `RNF-015`)

| ID | Prioridad | Atributo y Criterio |
|---|---|---|
| `RNF-001` | `P0` | **Baja fricción y fluidez**: interacción ágil en terminal con atajos consistentes, sin menús profundos que entorpezcan el ritmo de trabajo. |
| `RNF-002` | `P0` | **Prevención de sobreaprendizaje**: diferenciar correcciones puntuales de patrones recurrentes; detectar contradicciones y reglas obsoletas. |
| `RNF-003` | `P0` | **Transparencia y trazabilidad**: el usuario puede inspeccionar siempre por qué se propuso una habilidad y qué habilidades influyen en la ejecución actual. |
| `RNF-004` | `P0` | **Continuidad entre modos**: transición instantánea y sin pérdida de contexto entre Modo Autónomo (Panel) y Modo Copiloto (vivo). |
| `RNF-005` | `P0` | **Claridad visual sobre saturación**: jerarquía clara de estado y excepciones críticas en terminales estándar (desde `80x24`). |
| `RNF-006` | `P0` | **Privacidad y propiedad local**: historial de sesiones, telemetría y habilidades permanecen localmente bajo control exclusivo del usuario. |
| `RNF-007` | `P0` | **Modos de aprobación seguros**: soporte para `ask`, `read`, `auto` y `yolo`, exigiendo confirmación explícita en comandos destructivos, red o rutas sensibles. |
| `RNF-008` | `P0` | **Aislamiento de credenciales**: las claves API y tokens nunca se heredan por defecto a subprocesos de herramientas ni a agentes delegados. |
| `RNF-009` | `P0` | **Chequeos seguros**: las validaciones automáticas tras ediciones son estrictamente *parse-only*, sin ejecutar código arbitrario del workspace. |
| `RNF-010` | `P0` | **Manejo seguro de errores**: errores claros y accionables sin exponer secretos ni corromper archivos del proyecto. |
| `RNF-011` | `P0` | **Portabilidad nativa**: ejecución fluida Tier 1 en Linux y Windows con dependencias mínimas, manteniendo capa de plataforma modular para escalar a macOS (`DP-001`). |
| `RNF-012` | `P0` | **Resiliencia ante cierres abruptos**: recuperación segura de sesiones y limpieza ordenada de procesos hijos. |
| `RNF-013` | `P0` | **Arquitectura modular en Rust**: separación limpia entre núcleo de ejecución, protocolos (LLM/A2A), aprendizaje y capa TUI. |
| `RNF-014` | `P0` | **Mantenibilidad para 1 dev + agentes**: convenciones explícitas, pruebas automatizadas deterministas y puertas de verificación en CI. |
| `RNF-015` | `P0` | **Seguridad en protocolo A2A**: autenticación en Agent Cards, protección anti-SSRF al consultar tarjetas remotas, validación estricta JSON-RPC y límites de profundidad para evitar bucles entre agentes. |

---

## 3. Optimizaciones y Presupuestos de Ingeniería (`OPT-001` a `OPT-017`)

### 3.1. Presupuestos Duros de Runtime y Binario (Verificables en CI)
| ID | Métrica / Regla | Presupuesto |
|---|---|---|
| `OPT-001` | Tamaño del binario *release stripped* | **< 5 MB** (meta ambiciosa **< 3 MB**), sin runtimes pesados embebidos (ni JS/Python/Electron en el core). |
| `OPT-002` | Arranque en frío (`brisa --version` / primer frame) | **< 10 ms** (meta **< 5 ms**). |
| `OPT-003` | Memoria residente (RSS) en reposo | **< 20 MB** en sesión interactiva en reposo y techo controlado en sesiones largas. |
| `OPT-004` | Uso de CPU en reposo | **0% CPU** mientras espera red, teclado o watchers (I/O dirigido por eventos, cero *polling loops*). |

### 3.2. Eficiencia de Tokens y Prompt Caching
| ID | Optimización | Mecanismo |
|---|---|---|
| `OPT-005` | **Prompt caching determinista** | Serialización JSON con claves ordenadas, lista fija de herramientas por sesión, notas *append-only*, estrategias por proveedor y *cache warming* selectivo solo cuando genera ahorro neto. |
| `OPT-006` | **Núcleo mínimo de herramientas** | Enviar por defecto solo herramientas esenciales (`read_file`, `edit_file`/`apply_patch`, `write_file`, `bash`, `process`) y cargar herramientas secundarias/MCP bajo demanda. |
| `OPT-007` | **Read Ledger con SHA-256** | Registrar huella SHA-256 y metadatos (`mtime`/`inode`) de rangos leídos para omitir relecturas sin cambios y bloquear sobreescrituras ciegas. |
| `OPT-008` | **Plegado y compactación inteligente** | Plegar resultados envejecidos (*aged-output folding*), generar previews compactos de logs (inicio + errores/warnings + fin + ruta al log completo) y ejecutar compactación automática por ventana de contexto y costo. |
| `OPT-009` | **Lectura estructurada y búsqueda nativa** | Lectura por *outlines*/símbolos y búsqueda nativa rápida en workspace (respetando `.gitignore`, omitiendo binarios y rutas sensibles). |

### 3.3. Feedback Determinista, Resiliencia y A2A Ligero
| ID | Optimización | Mecanismo |
|---|---|---|
| `OPT-010` | **Bus de eventos y Change Observer** | Bus interno desacoplado + file watcher nativo del SO para reportar cambios incrementales y *stale reads* sin consumir turnos del modelo. |
| `OPT-011` | **Chequeos sintácticos acotados** | Validaciones *parse-only* tras ediciones con presupuesto estricto de cantidad y tiempo, reportando solo fallos o resoluciones. |
| `OPT-012` | **Concurrencia determinista de herramientas** | Ejecución paralela de lecturas/búsquedas independientes en una misma respuesta del modelo, preservando orden de salida y serializando mutaciones. |
| `OPT-013` | **Snapshots locales no intrusivos** | Soporte `/undo`, `/redo` y `/restore` sin escribir en el `.git` del proyecto, con cuotas de disco y limpieza en segundo plano. |
| `OPT-014` | **Sesiones append-only y HTTP/TLS persistente** | Persistencia incremental resistente a crashes y conexiones HTTP/TLS reutilizadas con streaming SSE y reintentos con *backoff*. |
| `OPT-015` | **Aislamiento anti-injection y saneado** | Etiquetas internas con código aleatorio por sesión para notas/instrucciones y saneado estricto UTF-8 en entradas y salidas. |
| `OPT-016` | **Telemetría local y benchmarks pareados** | Registro en `usage.jsonl` (tokens cacheados/no cacheados, TTFT, `tool_ms`, intervenciones, habilidades) y suite reproducible con/sin optimizaciones. |
| `OPT-017` | **Transporte A2A compacto** | Reutilización de la pila HTTP/SSE en Rust (loopback/Unix socket local) sin inflar el binario, intercambiando artefactos/resúmenes acotados entre agentes. |

---

## 4. Criterios de Aceptación v1.0 (`CA-001` a `CA-018`)

| ID | Criterio Verificable |
|---|---|
| `CA-001` | Redirección en vivo en Modo Copiloto sin reiniciar la sesión ni perder el avance previo. |
| `CA-002` | Pausa explícita, ajuste manual de paso/definición y reanudación exacta desde el punto pausado. |
| `CA-003` | Detección retrospectiva y en vivo de patrones recurrentes confusión→corrección sin dispararse ante correcciones únicas. |
| `CA-004` | Propuesta de borrador de habilidad con evidencia trazable y activación únicamente tras aprobación humana explícita. |
| `CA-005` | Disminución medible de correcciones repetitivas en sesiones posteriores tras aprobar una habilidad. |
| `CA-006` | Gestión completa de habilidades (listar, editar, activar/desactivar, eliminar) con visibilidad de habilidades activas en sesión. |
| `CA-007` | Supervisión simultánea de múltiples flujos autónomos en el Panel TUI con progreso y alertas claras ante bloqueos o bucles. |
| `CA-008` | Transición bidireccional instantánea Panel Autónomo ↔ Modo Copiloto sin pérdida de contexto. |
| `CA-009` | Cumplimiento automatizado en CI de los presupuestos `OPT-001`..`OPT-004` (binario, arranque, RSS, 0% idle CPU). |
| `CA-010` | Benchmarks pareados demostrando ahorro neto de tokens y turnos mediante caching + feedback determinista + plegado (`OPT-005`..`OPT-012`, `OPT-016`). |
| `CA-011` | Recuperación segura tras `/undo`, `/restore` y cierre abrupto sin alterar `.git` ni perder historial de sesión. |
| `CA-012` | Auditoría de seguridad y privacidad sin hallazgos críticos (credenciales aisladas, aprobaciones, chequeos *parse-only*, cero fuga local). |
| `CA-013` | Operación multi-proveedor verificada (mínimo 2 proveedores distintos + endpoint OpenAI-compatible) con `/handoff` limpio entre proveedores. |
| `CA-014` | Flujo multi-agente end-to-end vía protocolo A2A (descubrimiento por Agent Card, delegación streaming SSE, escalamiento `input_required` resuelto en Panel/Copiloto y entrega de artefacto final). |
| `CA-015` | Flujo HDD completo en Modo Copiloto: bloqueo físico pre-`DEV`, Matriz de Decisión validada + Crítico Adversarial, `spec_hash` vinculante, `BACKTRACK` limpio y `/dispatch` al Modo Autónomo. |
| `CA-016` | Fábrica autónoma de 5 etapas end-to-end: Coordinador sin escritura, bloqueo de merge sin evidencia verificada, desvío obligatorio de Zonas Protegidas, *Pre-Flight* `auto-land`, *ratcheting* con HITL y conmutación 2 pestañas con jerarquía invertida en `80x24+`. |
| `CA-017` | Motor TDD estricto validado con suite adversarial cubriendo `V1`–`V7`: bloqueo de edición directa/shell/symlink/config/inline `#[cfg(test)]`, rechazo de `CompileError`+`assert!(true)` y `0 tests`, auto-curación atómica + Circuit Breaker, preservación de prompt caching (`OPT-005`), escape hatch `/tdd amend`, Holdout invisible y *Mutation-Lite* en Fábrica Autónoma. |
| `CA-018` | Transparencia continua de progreso verificada en E2E: checklist vivo `update_steps` con schema fijo (`OPT-005`), bloqueo pre-mutación en `Strict`, nudge acotado pre-`EndTurn`, persistencia `StepsUpdated`, visualización en `80x24+` (`Alt+T`) y sincronización automática de `FlowRow.progress_pct`. |
