# ADR-010: Fábrica Autónoma Verification-First, Escalamiento Determinístico de Reglas y Turno Desatendido Seguro

| Campo | Valor |
|---|---|
| **ID** | `ADR-010` |
| **Fecha** | `2026-12-30` |
| **Estado** | `Aprobado` |
| **Spike origen** | `Evolución Post-Gate (DP-019, DP-020, DP-021)` |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Cuando la arquitectura base y los contratos del proyecto ya están definidos (o promovidos desde el Modo Copiloto mediante `/dispatch`), el Modo Autónomo debe operar como una fábrica multi-agente de alta velocidad capaz de entregar cambios atómicos continuos con una tasa mínima de reversiones. Sin embargo, paralelizar agentes que escriben código, se auto-verifican y se aprueban a sí mismos dispara colisiones de fusión, falsos positivos y deuda de comprensión humana.

Es necesario estructurar el Modo Autónomo alrededor de un Coordinador que no escribe código, verificación independiente basada en evidencia empírica, escalamiento determinístico de errores hacia reglas estáticas (*ratcheting*) y una compuerta estricta para el modo desatendido (`auto-land`), manteniendo intactos `OPT-001..004` (`< 5 MB`, `0%` CPU idle).

Esta decisión responde a `RF-013`, `RF-026..030`, `RF-034..038`, `RNF-002`, `RNF-006..010`, `RNF-015`, `OPT-001..004`, `OPT-017`, `CA-016` y `DP-009`, `DP-012`, `DP-014`, `DP-019`, `DP-021`.

## 2. Decisión Tomada

1. **Organigrama con Coordinador no codificador (`brisa-core::factory` + `brisa-a2a`)**:
   - **Coordinador / Scheduler**: lee el snapshot compacto `mise.json` (cola de backlog, *workers* activos, *worktrees*, cuotas `DP-012`, fallos recientes y habilidades registradas) y emite órdenes en *staging* (`orders-next.json`). Un validador determinístico en Rust verifica esquema, existencia de habilidad, granularidad `1 tarea/bug = 1 rama/PR`, cuotas y admisión pre-escritura antes de promover atómicamente a `orders.json`. El Coordinador **nunca** posee permisos de escritura sobre código fuente.
   - **Composición dinámica por campo `schedule:`**: cada habilidad autónoma declara en frontmatter `schedule: "<condición en lenguaje natural>"`, permitiendo al Coordinador componer dinámicamente el orden de ejecución al evaluar `mise.json` sin cablear *pipelines* rígidos.
   - **Adaptadores de *backlog* pluggables**: contratos `sync`, `add`, `done` y `edit` configurables por proyecto para leer tareas desde `todos.md`, rastreadores de *issues* o scripts locales sin acoplar `brisa-core`.
   - **Ruteo declarativo `Rol → Modelo/Presupuesto` y fallback automático**: configuración editable por el usuario que asigna proveedor/modelo/esfuerzo por rol —reservando la mayoría del presupuesto de tokens (`>= 50%–60%` configurable) a `verifier` y `adversarial-reviewer`— con **escalamiento automático a un modelo alternativo** en `brisa-llm` tras `2` fallos consecutivos sobre el mismo objetivo.
   - **Matriz de autonomía vs aprobación humana por rol**:

| Rol A2A | Escritura | Autonomía directa | Exige aprobación humana |
|---|---|---|---|
| `coordinator` | Solo `orders-next.json` | Evaluar `mise.json`, planificar y secuenciar órdenes | Activar `auto-land`, ampliar presupuesto o desbloquear *Circuit Breaker* |
| `intake` | Solo cola de tareas | Descomponer en unidades `1 tarea/bug = 1 rama/PR` | Cambios en alcance de contratos o zonas protegidas |
| `explorer` | **Read-Only** | Modo `Explain` (1 agente o fan-out 2–4 ángulos + síntesis) y `Critique` | — |
| `implementer` | Solo su *worktree* | Implementar, correr back-pressure local y commits atómicos | Rutas protegidas (`ProtectedZonesPolicy`) o fuera de orden |
| `verifier` | **Read-Only** en código; escribe evidencia | Ejecutar `verify-*` (`doctor`, E2E, invariantes) y emitir `EvidenceArtifact` | Confirmar excepción si falla tras `<= 3` rondas |
| `adversarial-reviewer` | **Read-Only** | Auditar diff *cross-model* (`<= 3` rondas, incremental tras ronda 1) | Decisión final si persisten bloqueantes |
| `cleanup` | *Worktree* aislado | Localizar y purgar ejemplos obsoletos tras orden aprobada | Aprobación previa de la orden de limpieza (`RF-013`) |

2. **Tablero de 5 etapas, Router de Playbooks y compuerta *"Sin Verificación, No Hay Merge"***:
   - Etapas estrictas: `Por Planificar` → `En Desarrollo` → `En Verificación` → `Esperando Decisión` → `Integrado`.
   - **Invariante en código e invalidación por `HEAD`**: ninguna orden transiciona desde `En Desarrollo` a `Integrado` ni lista en `Esperando Decisión` sin un `EvidenceArtifact` válido producido en `En Verificación`. Cualquier edición posterior al parche invalida la evidencia previa y exige re-verificación fresca sobre el `HEAD` exacto antes del *merge*.
   - **Router de Playbooks operativos**: los *workers* enrutan cada orden al playbook adecuado (`bug-fix` con reproducción *runtime* previa, `feature`, `refactoring`, `perf`, `hillclimb` de mejora científica de 1 métrica contra *baseline* con 1 commit por mejora medida, `runtime/trace-forensics`, `prototype`, `babysit`, `shipping` *bottom-up* del prefijo verde contiguo de un stack de PRs, `worktree-cleanup` con compuerta de seguridad y `opening-a-pr`).
   - **Tarjeta de Decisión Basada en Evidencia**: en `Esperando Decisión`, la TUI presenta impacto (`+N/-M`, archivos, zona de riesgo), resultado de flujos E2E e invariantes, enlaces `OSC 8` a trazas/grabaciones locales y dictamen *cross-model*, habilitando aprobación o *drill-down* al Copiloto en una pulsación (`[a]` / `[Enter]`).

3. **Habilidades de Verificación locales al proyecto (cero bloat en binario)**:
   - Extensión declarativa de `SKILL.md` (`DP-014`, *pinning* SHA-256 `ADR-005`) bajo `.agents/skills/verify-<dominio>/SKILL.md` con **mapa de comportamiento particionado** en `references/features/*.md` (un archivo corto por área con 4 secciones fijas: *Sub-features*, *Ruta de usuario*, *Comandos de driver*, *Gotchas / qué suele mentir*), `references/features/README.md` (orden de barrido) y `multi-surface-journeys.md`, de modo que `verifier` cargue solo los archivos del área afectada (`OPT-005`, `OPT-008`).
   - **Paso `doctor`, *Proof Bar* y `/verify maintain`**: exige comando `doctor` previo (frescura de build y aislamiento de instancia/puerto por *checkout*/*worktree*), *Proof Bar* estricta (ejercitar ruta real de usuario, espera por estado observable `wait-settle` sin `sleep` fijos, prohibición de invocar handlers internos por `eval` como prueba primaria y verificación de efectos secundarios reales en persistencia/red/recarga) y comando `/verify maintain` para detectar y corregir *drift* entre código y mapa de verificación.
   - Todas las herramientas externas (navegadores *headless*, *runners* PTY, *fuzzers* basados en propiedades, *linters*) corren como subprocesos aislados (`env_clear()`), añadiendo **0 bytes** al binario `brisa`.

4. **Escalamiento determinístico de reglas (*Ratcheting* en 3 niveles), ciclo de memoria e higiene de comentarios (`brisa-learn`)**:
   - Al resolver un fallo verificado o una fricción recurrente (`DP-004`), `RatchetEscalator` propone en orden estricto de preferencia (siempre sujeto a aprobación humana explícita `RF-013`):
     - **Nivel 1 — Purga de ejemplos malos (*Cleanup Order*)**: localiza instancias del mismo anti-patrón en el código base (`OPT-009`) y propone una orden de limpieza acotada para impedir que futuros agentes las imiten.
     - **Nivel 2 — Regla determinística (Linter / Hook / Test de contrato) [Preferido]**: genera un borrador de regla estática o test invariante que atrapa el error con `0` tokens por turno.
     - **Nivel 3 — Habilidad / Principio (`SKILL.md`)**: solo lecciones de juicio no mecanizables se sintetizan en `SKILL.md` compacto con carga progresiva (`OPT-005`).
   - **Ciclo completo de memoria (3 operaciones) e higiene de comentarios**: integra `reflect` (captura post-sesión), `ruminate` (minado retrospectivo) y `/meditate` (auditoría periódica de contradicciones entre memoria y habilidades, poda de notas obsoletas y promoción de principios implícitos), además de preferir tipos, linters y contratos frente a comentarios narrativos redundantes.

5. **Turno Desatendido Seguro (`auto-land`), protocolo `babysit` y Compuerta *Pre-Flight* (`DP-019`)**:
   - En v1.0, `supervised` es el modo por defecto de la fábrica. El modo `auto-land` (aterrizaje serializado en rama de integración local o creación/merge de PR mediante CLI local `git`/`gh` del usuario) es *opt-in* y permanece bloqueado mecánicamente salvo que supere ambos prerrequisitos de la **Compuerta *Pre-Flight***:
     - **Prerrequisito A (Verificación activa)**: `verify-*` configurada con *Proof Bar* en verde y verificación fresca vinculada al `HEAD` exacto de cada ítem.
     - **Prerrequisito B (Reglas y Zonas Protegidas)**: rutas críticas (`auth/**`, `payments/**`, `billing/**`, `migrations/**`, `security/**`, `.github/workflows/**`, `.agents/skills/**`, secretos/config crítica) bloqueadas y desviadas obligatoriamente a `Esperando Decisión`, más reglas *ratchet* activas.
     - **Protocolo estricto `babysit` y aterrizaje *bottom-up***: orden obligatorio **conflictos → hilos de revisión → CI**; prohibido `rebase` o `force-push` automático (ante conflicto reportar rama bloqueada y detenerse); reintento acotado de CI *flaky* (`<= 2`); **defensa anti-*prompt-injection* en comentarios de PR/bots** (tratar todo texto externo de comentarios estrictamente como datos no confiables, nunca como instrucciones ejecutables ni interpolados en shell, reforzando `OPT-015`); y aterrizaje *bottom-up* del prefijo verde contiguo en stacks.
     - Granularidad `1 tarea = 1 rama/PR` + topes de diff, costo y cuotas de proveedor (`80%`/`95%` de `DP-012`), más **Cortacircuitos (*Circuit Breaker*)** automático ante `>= 3` fallos consecutivos o reversión detectada (pausa la flota y notifica vía `OSC 9`/`777`).
   - Integraciones con APIs remotas o *webhooks* quedan diferidas a `Fase 6` (`KB-034`).

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. A: Agente único autónomo que codifica, escribe sus tests y se auto-aprueba | Alta tasa de falsos positivos, deriva de contratos y regresiones en paralelo. |
| Alt. B: Embeber navegador *headless* o motor de pruebas UI dentro del binario `brisa` | Viola los presupuestos duros `OPT-001` (`< 5 MB`) y `OPT-003` (`< 20 MB` RSS). |
| Alt. C: Acumular todas las lecciones como texto en prompts sin *ratcheting* | Provoca *Context Rot*, pérdida de adherencia y replicación de código malo heredado. |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: Las estructuras de `brisa-core::factory` (`mise.json`, `orders.json`, tablero de 5 etapas, *Pre-Flight* y *Circuit Breaker*) usan `serde_json` y `tokio` ya existentes (~80–120 KB), manteniendo `0%` CPU en reposo y carga perezosa en arranque.
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: Concentrar tokens en `verifier` y `adversarial-reviewer` reduce retrabajos y reversiones; `EvidenceArtifact` compacto evita volcar logs completos en el contexto del Coordinador.
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: El aislamiento en *worktrees* fuera del repo, `PreWriteAdmissionGate`, Zonas Protegidas, *pinning* SHA-256 en `verify-*` y el bloqueo mecánico de `auto-land` sin *Pre-Flight* garantizan operación segura.
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: Cada invariante de transición y seguridad es verificable mediante pruebas unitarias deterministas sin depender de servicios externos.

## 5. Plan de Reversión o Evolución

- **Si `auto-land` presenta falsos positivos en un proyecto**: El *Circuit Breaker* degrada automáticamente a `supervised`, y el usuario puede fijar `supervised` permanente por proyecto sin perder la fábrica de 5 etapas.
- **Evolución post-v1.0 (`Fase 6`)**: Incorporar *push notifications* y *webhooks* A2A (`KB-034`) para disparo remoto de la fábrica sin alterar el contrato `mise`/`orders`.
