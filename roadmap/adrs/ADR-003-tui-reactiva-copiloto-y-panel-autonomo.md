# ADR-003: Arquitectura de Interfaz TUI Reactiva (`brisa-tui`), Degradación Progresiva y Backends `--plain`/`--json`

| Campo | Valor |
|---|---|
| **ID** | `ADR-003` |
| **Fecha** | `2026-12-29` |
| **Estado** | `Aprobado` |
| **Spike origen** | `SPIKE-03` (`KB-003`) |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Brisa debe operar íntegramente en terminal ofreciendo simultáneamente un Modo Copiloto en vivo con composer no bloqueante, cola editable, *steering* inmediato y pausa explícita; un Panel Autónomo multi-flujo con alertas A2A y cuotas por proveedor; y modos no interactivos para scripts/pipelines. Todo ello debe mantenerse legible desde `80x24`, adaptarse a terminales amplios (`>= 120` y `>= 140` columnas), funcionar de forma nativa en Linux y Windows Tier 1 (ConPTY/Windows Terminal) y cumplir `0%` CPU en reposo.

Esta decisión responde a `RF-001`..`RF-008`, `RF-016`..`RF-020`, `RF-022`, `RF-023`, `RNF-001`, `RNF-004`, `RNF-005`, `OPT-001`, `OPT-004`, las definiciones cerradas `DP-001`, `DP-003`, `DP-010`, `DP-012`, y se alinea con `ADR-001` y `ADR-008`.

## 2. Decisión Tomada

Se adopta la **Alternativa A de `SPIKE-03`**: motor TUI basado en `ratatui` + `crossterm` dirigido por un **loop reactivo único (`tokio::select!`)** más backends alternativos `--plain` y `--json` sobre un contrato común de eventos (`CoreEvent` / `UiSink`):

1. **Loop reactivo único `0%` CPU en reposo**: Multiplexación de `crossterm::event::EventStream`, canal de eventos del núcleo (`mpsc`) y un timer de *coalescing* de frames (`<= 16 ms`) armado **exclusivamente** cuando existen deltas SSE pendientes (`dirty == true`), sin timers ni *polling loops* en reposo (`OPT-004`).
2. **Degradación progresiva (`DP-003`)**:
   - `DEC 2026` (Synchronized Output) para eliminar parpadeo en ráfagas SSE.
   - Negociación progresiva de Kitty Keyboard Protocol con limpieza garantizada al salir y fallback automático para Windows ConPTY/Windows Terminal, SSH y multiplexores.
   - Color progresivo: TrueColor 24-bit → 256 colores → 16 colores → monocromo estricto con `NO_COLOR`.
   - Soporte opcional de `OSC 8` (enlaces), `OSC 52` (portapapeles) y `OSC 9`/`777` (notificaciones discretas `RF-019`).
   - Layout responsivo con base obligatoria `80x24`, vista expandida `>= 120` cols y panel contextual lateral en `>= 140` cols.
3. **Backends `--plain` y `--json` (`RF-023`)**: Desacoplados mediante `UiSink` para entregar texto limpio sin pantalla alterna en `--plain` y NDJSON versionado línea a línea en `--json`.
4. **Integración Copiloto / Panel / Cuotas (`DP-010`, `DP-012`, `RNF-004`)**: Composer concurrente no bloqueante con cola editable (`Enter`/`Up`/`Esc`), máquina de estados de *steering* (`Ctrl+G`/`Alt+Enter`), pausa (`Ctrl+Space`/`Space`), preservación ortogonal de borrador y scroll al alternar con `Ctrl+P`, y vista detallada de cuotas/métricas (`q`/`m`).

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. B: Renderer ANSI directo ligero sin framework de widgets | Alto costo de implementación y mantenimiento en 1 dev + agentes (`RNF-014`) para tablas multi-flujo, modales, cálculo de anchos Unicode y quirks de ConPTY. |
| Alt. C: Híbrido inline ANSI (Copiloto) + pantalla alterna (`ratatui` Panel) | Introduce complejidad de sincronización de cursor/scrollback al alternar con `Ctrl+P` y presenta inconsistencias visuales en Windows ConPTY y multiplexores SSH. |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: `crossterm` + `ratatui` sin features innecesarias añade una huella acotada compatible con el presupuesto `< 5 MB` definido en `ADR-001` (sujeto a validación empírica en la PoC de `SPIKE-03` tras instalar `rustup`). El diseño por eventos garantiza `0%` CPU en reposo.
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: La cola de mensajes (`Enter`), el *steering* inmediato (`DP-010`) y la visibilidad preventiva de `Ctx%` y cuotas `80%`/`95%`/`429` (`DP-012`) reducen reintentos, desperdicio de contexto y truncamientos por límite de tasa.
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: El aislamiento de vistas modales garantiza confirmación humana explícita en aprobaciones de habilidades y resolución de estados A2A (`input_required`/`auth_required`); `OSC 8`/`52` nunca exponen secretos redactados (`DP-013`).
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: `brisa-tui` permanece desacoplado de `brisa-core`, `brisa-llm` y `brisa-a2a` mediante `CoreEvent`/`CoreCommand`, habilitando pruebas PTY deterministas en `80x24` y `140x40`.

## 5. Plan de Reversión o Evolución

- **Si la PoC supera `OPT-001` (`> 5 MB`)**: Auditar features de `ratatui` (desactivar backends/widgets no usados) con `cargo bloat`; en último extremo, sustituir solo la capa de widgets conservando el loop `tokio::select!`, `CoreEvent` y los backends `--plain`/`--json`.
- **Evolución post-v1.0**: La separación entre estado de aplicación (`AppState`) y renderizador permite incorporar vistas paralelas adicionales en pantallas ultrapanorámicas sin romper `80x24`.

## 6. Adenda de Integración Dual-Mode (`DP-021`, 2026-12-30)

1. **Barra superior de 2 pestañas de modo**: `[1:COPILOTO]` y `[2:AUTÓNOMO]` (`Ctrl+P` / `Alt+1` / `Alt+2` / clic opcional), eliminando pestañas auxiliares de Skills o Cuotas para mantener simetría operativa.
2. **Jerarquía visual invertida según el modo activo**:
   - **En `[1:COPILOTO]`**: la colaboración en vivo con agentes (razonamiento, herramientas, composer/cola y vista HDD/Matriz bajo demanda con `Alt+H`/`Alt+M`) ocupa el protagonismo (~75–80% del viewport); el bloque de **tokens (`Ctx%`, cache, costo) y `%` de cuotas por proveedor** se muestra como sección secundaria siempre visible (franja fija compacta de 2 líneas en `80x24` o columna lateral derecha en `>= 120–140` cols).
   - **En `[2:AUTÓNOMO]`**: el **dashboard de la fábrica de 5 etapas** (`Plan`, `Dev`, `Verify`, `Decision`, `Merged`), alertas/Zonas Protegidas y el **bloque prominente de tokens/cuotas** ocupan el protagonismo (~65–70%); la sección secundaria siempre visible (~30–35%) muestra un **feed en vivo de actividad de agentes** (comandos ejecutados y archivos leídos/editados, filtrable al worker seleccionado con `f`).
3. **Modales/overlays bajo demanda**: el Gestor de Habilidades (`Ctrl+K`, con indicador discreto en cabecera ante propuestas pendientes) y la vista extendida de Cuotas/reset timers (`q`) operan como overlays cerrables con `Esc`.
4. **Checklist vivo de progreso (`KB-046`, `RF-041`)**: en `80x24` `[1:COPILOTO]` muestra franja fija compacta `[Progreso done/total pct%] ▶ <paso>` y en `>= 120` cols divide la columna lateral entre Tokens/Cuotas y Progreso Vivo; en `[2:AUTÓNOMO]` cada `FlowRow` sincroniza su `%` desde el checklist y `Alt+T` abre el overlay detallado en ambos modos.
