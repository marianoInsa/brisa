# ADR-009: Motor HDD en Modo Copiloto, Compuertas Determinísticas y Ejecución Asíncrona sin Tiempos Muertos

| Campo | Valor |
|---|---|
| **ID** | `ADR-009` |
| **Fecha** | `2026-12-30` |
| **Estado** | `Aprobado` |
| **Spike origen** | `Evolución Post-Gate (DP-017, DP-018, DP-020)` |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

El Modo Copiloto de Brisa ofrece colaboración en vivo sobre el código (`RF-001..008`), pero sin compuertas previas de diseño los agentes de código amplifican concepciones erróneas (*misconceptions*), ejecutan ediciones prematuras sin evidencia suficiente, sufren deriva de especificación (*SLUMP*), exhiben sicofancia hacia la primera hipótesis del usuario y generan esperas pasivas frente a la terminal.

Es necesario dotar al Modo Copiloto de una disciplina de diseño deliberado basada en *Hammock-Driven Development* (HDD) con sensores determinísticos en Rust, sin convertir el flujo en burocracia tipo Waterfall, sin crear carpetas ocultas dentro de los repositorios del usuario (`DP-006`) y preservando los presupuestos duros (`OPT-001..004`).

Esta decisión responde a `RF-001..008`, `RF-031..033`, `RNF-001`, `RNF-004`, `RNF-006`, `OPT-001..005`, `OPT-012`, `DP-002`, `DP-006`, `DP-017`, `DP-018` y `DP-020`.

## 2. Decisión Tomada

1. **Tres perfiles de triaje por riesgo (`DP-018`)**:
   - **Rápido (Zona Verde — default al abrir Copiloto)**: colaboración en vivo directa con *Problem Statement* breve (1–3 líneas) y chequeo automático contra `glossary.md` y el código base, omitiendo la incubación obligatoria.
   - **Estándar (Zona Amarilla)**: ejecuta las 6 fases analíticas y de diseño completas (`DESCRIBE..DEV`), scouts asíncronos de solo lectura, Matriz de Decisión (`>= 2` alternativas + `status_quo`), Crítico Adversarial en ventana limpia y pausa deliberada previa a `DEV`.
   - **Profundo (Zona Roja — arquitectura central, auth, pagos, migraciones)**: añade compuerta durable `INCUBATE` (ventana mínima configurable, por defecto nocturna), cero paralelismo de escritura durante el diseño y verificación en entorno realista sin *stubs* propios.
   - Conmutación inmediata mediante `Alt+H` o `/hdd [fast|std|deep]`, con sugerencia automática no intrusiva cuando se detectan tareas multi-archivo o zonas protegidas.

2. **Máquina de estados de 10 estados y 5 compuertas determinísticas (`brisa-core::design`)**:
   - Estados explícitos: `DESCRIBE`, `DIAGNOSE`, `DELIMIT`, `DIRECTION`, `INCUBATE`, `DESIGN`, `DEV`, `VERIFY`, `DONE` y `DECIDED_NO_BUILD`.
   - **Compuerta 1 (Bloqueo físico pre-`DEV` y sandbox exploratorio)**: durante `DESCRIBE..DESIGN`, `WriteGatePolicy` en `brisa-core::security` rechaza determinísticamente cualquier `write_file`, `edit_file` o comando shell mutante fuera de `<design_dir>/<id>/` y del directorio desechable `scratch/<id>/` (reservado a programación exploratoria científica; prohibida la copia o fusión automática desde `scratch/` al código productivo).
   - **Compuerta 2 (Transiciones condicionadas a evidencia y `spec_hash` inmutable)**:
     - `DESCRIBE → DIAGNOSE`: bloquea si detecta soluciones incrustadas o síntomas sin atribución (`"X dice Y"`).
     - `DIAGNOSE → DELIMIT`: rechaza formulaciones *"no tenemos la funcionalidad X"*, exige hechos conocidos, restricciones explícitas, al menos un marcador `?` (o resolución documentada) y experimento ejecutado con plantilla previa si `work_type == bug`.
     - `DELIMIT → DIRECTION`: exige aprobación humana y calcula `spec_hash = SHA-256(03-problem-statement.md)`, inyectado de forma inmutable al inicio de cada sesión posterior para impedir deriva de especificación.
     - `DIRECTION → INCUBATE/DESIGN`: valida `05-decision-matrix.json` con `>= 2` alternativas estructuralmente distintas, `status_quo` obligatorio si modifica código existente, prohibición de columnas *"totalmente verdes"* sin `challenge`/`blocking`, presencia de `?`, casos de uso con `how_mechanism == PENDING_DESIGN` y reporte completo del Crítico Adversarial.
     - `DESIGN → DEV`: valida que `06-design-plan.md` referencia el `spec_hash` vigente, completa el campo `How` de cada caso de uso, acota `files_to_modify` y fija `backtrack_triggers`.
   - **Compuerta 3 (Incubación durable `INCUBATE` y `hammock-inbox.md`)**: suspende el flujo sobre almacenamiento JSONL (`DP-002`, `0%` CPU en reposo) con `spec_hash`, TTL y claves de idempotencia `(workflow_id, step_name)`. El comando `/inbox "<idea>"` captura ideas cruzadas sin perturbar el hilo activo; reanudar exige revisión consciente de entradas nuevas y verificación del `spec_hash`.
   - **Compuerta 4 (`BACKTRACK` limpio)**: si `DEV` o `VERIFY` contradice un hecho de `02-diagnose.md` o dispara un `backtrack_trigger`, invalida el `spec_hash`, regresa explícitamente a diseño y descarta por completo el *worktree* fallido antes de iniciar el siguiente intento.
   - **Compuerta 5 (`DECIDE` transversal y topes externos)**: permite recortar alcance o cerrar como `DECIDED_NO_BUILD` desde cualquier estado. Externamente al modelo impone tope duro de `<= 3` rondas automáticas de revisión, `<= 3` errores consecutivos y auditoría de procesos (bloqueo de `--no-verify` o reportes de éxito sin comando ejecutado).

3. **Sustrato de artefactos HDD fuera del repositorio (`DP-017`)**:
   - Almacenamiento por defecto en `<brisa_data_dir>/projects/<repo-hash>/design/<id>/` y `<brisa_data_dir>/projects/<repo-hash>/scratch/<id>/`, manteniendo cero carpetas `.brisa/` o `.hammock/` dentro del repositorio. Comando opcional `/design export` para copiar diseños aprobados a `docs/design/`.
   - **Cabecera reflexiva transversal**: todos los artefactos de fase (`01..07`) portan cabecera obligatoria de 4 campos (`what_we_know`, `what_we_need_to_know`, `where_we_are_at`, `where_we_are_going`).
   - **Contrato de esquema de los 9 artefactos**:

| Artefacto | Campos / Estructura Obligatoria |
|---|---|
| `glossary.md` | `term`, `succinct_definition`, `forbidden_aliases`, `status` (`active`\|`deprecated`), `last_verified_commit` |
| `01-describe.md` | Párrafo único de síntomas/contexto con atribución `"X dice Y"`, sin soluciones incrustadas |
| `02-diagnose.md` | `work_type` (`bug`\|`capability_gap`), `known_facts`, `context_and_scale`, `explicit_constraints`, `unstated_requirements`, `known_unknowns` (`?`), `hypotheses_and_experiments` (`prewritten_result_template`, `scratch_experiment_path`), `codebase_evidence_refs`, `prior_art_critique` |
| `03-problem-statement.md` | `symptom_to_problem_title`, `problem_statement_succinct`, `explicitly_out_of_scope`, `approved_by_human`, `approved_at`, `spec_hash` |
| `04-use-cases.md` | `what_user_accomplishes`, `how_mechanism` (bloqueado en `PENDING_DESIGN` hasta `DESIGN`) |
| `05-decision-matrix.json` | `decision_question`, `salient_criteria`, `candidate_approaches` (`>= 2` + `status_quo`), `matrix_cells` (`objective_aspect_text`, `judgment_tag` en `neutral`\|`challenge`\|`blocking`\|`desirable`, `inline_questions`), `document_of_despair` |
| `06-design-plan.md` | `selected_approach_id`, `problem_statement_hash`, `module_boundaries`, `public_contracts_and_invariants`, `files_to_modify`, `use_case_how_mappings`, `external_verification_commands`, `backtrack_triggers` |
| `07-progress-handoff.md` | `spec_hash`, `completed_units`, `git_commit_shas`, `current_blocker`, `open_assumptions`, `next_atomic_step` |
| `hammock-inbox.md` | Registro *append-only* (`timestamp`, `idea_text`, `target_problem_id`) |

4. **Protocolos anti-sicofancia y eliminación de tiempos muertos**:
   - Ocultamiento de preferencia en `DIRECTION` (generar alternativas divergentes antes de consultar la preferencia del usuario) y Crítico Adversarial en ventana limpia/cross-model (`brisa-llm`) buscando entrelazamiento (*complecting*), columnas totalmente verdes, ausencia de `?`, deriva y soluciones sobredimensionadas.
   - Scouts *read-only* en paralelo (`OPT-012`) durante `DESCRIBE`/`DIAGNOSE` sin *worktrees* ni conflictos.
   - *Cognitive Pipelining* con tope duro `MAX_COGNITIVE_FLOWS = 2` (un flujo aprobado corriendo `DEV + VERIFY` en segundo plano mientras el usuario diseña o incuba otro flujo).
   - *Thread-per-Phase* en franja `40%–60%` de contexto (`OPT-005`) y *Reasoning Sandwich* (`High` en `DIAGNOSE`, Crítico Adversarial y `VERIFY`; `Medium`/`Fast` en pasos acotados de `DEV`).

5. **Horizontes de retroalimentación y anti-patrones bloqueados**:
   - **Tres horizontes**: *Inner Loop* (sensores locales silenciosos ante éxito), *Outer Loop* (verificación independiente en frontera de cambio) y *Meta Loop* (conversión mecánica de correcciones recurrentes hacia `brisa-learn`).
   - **Invariantes anti-patrón**: prohibido sobre-restringir el *cómo* táctico mientras se deja ambiguo el *qué* funcional; paralelizar escritura únicamente después de estabilizar verificación de una sola unidad (*parallelize last*); suprimir salidas verbosas de chequeos en verde para proteger la ventana de contexto.

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. A: Reglas de diseño solo en prompts de sistema sin bloqueo físico ni validadores | Cumplimiento parcial (~70%), vulnerable a compromiso prematuro, sicofancia y olvido de restricciones en sesiones largas. |
| Alt. B: Imponer HDD Profundo obligatorio para toda tarea desde el inicio | Introduce fricción tipo Waterfall en cambios repetitivos o triviales; contradice `RNF-001`. |
| Alt. C: Guardar artefactos HDD y `scratch/` dentro del repositorio por defecto | Ensucia `git status` en proyectos de terceros y contradice la política de repositorio limpio (`DP-006`). |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: La máquina de estados, el validador de matriz (`serde_json` ya presente) y `WriteGatePolicy` añaden una huella mínima estimada (`< 100 KB`), sin impacto en arranque frío (carga perezosa) y manteniendo `0%` CPU en reposo gracias a pausas durables dirigidas por eventos.
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: *Thread-per-Phase* mantiene el contexto en `40%–60%` preservando prefijos cacheados; *Reasoning Sandwich* evita agotar tiempo y tokens en pasos mecánicos de `DEV`; la validación determinística suprime salidas verdes verbosas.
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: El bloqueo físico pre-`DEV` impide mutaciones accidentales durante el análisis; el sandbox `scratch/` queda aislado; todos los artefactos HDD respetan redacción `DP-013` y permisos `0700`/`0600` (DACL NTFS) en `<brisa_data_dir>`.
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: El módulo `brisa-core::design` encapsula estados, artefactos y compuertas con pruebas unitarias negativas deterministas.

## 5. Plan de Reversión o Evolución

- **Si un flujo legítimo requiere editar un archivo fuera de diseño antes de `DEV`**: El usuario puede cambiar al perfil `Rápido` (`Alt+H`) o usar `DECIDE` para ajustar alcance explícitamente, sin relajar las compuertas en `Estándar`/`Profundo`.
- **Si en el futuro se requiere versionado colaborativo de diseños**: El comando `/design export` permite exportar a `docs/design/` sin cambiar el almacenamiento local por defecto.
