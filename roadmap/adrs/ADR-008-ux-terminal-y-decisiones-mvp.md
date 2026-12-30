# ADR-008: Arquitectura de Interacción Terminal Dual (Copiloto / Panel) y Atajos Sin Colisiones

| Campo | Valor |
|---|---|
| **ID** | `ADR-008` |
| **Fecha** | `2026-12-29` |
| **Estado** | `Aprobado` |
| **Spike origen** | `SPIKE-07` (`KB-007`) |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Brisa opera íntegramente en terminal y debe permitir transicionar sin pérdida de contexto entre colaboración en tiempo real (Modo Copiloto), supervisión multi-flujo (Panel Autónomo) y aprobación/gestión de habilidades aprendidas (`RF-001`..`RF-020`, `RF-029`). La interfaz debe ser completamente legible desde terminales `80x24` (`RNF-005`), ofrecer baja fricción (`RNF-001`, `RNF-004`), mantener compatibilidad con modo `--plain` (`RF-023`) y respetar `OPT-001`..`OPT-004`.

## 2. Decisión Tomada

Se adopta una **arquitectura TUI modal con barra de estado persistente y atajos de teclado sin colisiones POSIX** (Alternativa A de `SPIKE-07`):

1. **Vistas dedicadas en `80x24+` y degradación progresiva (`DP-003`, `DP-012`)**: Tres vistas principales conmutables (`COPILOTO`, `PANEL AUTÓNOMO`, `GESTOR DE HABILIDADES`), más vista detallada de cuotas/métricas (`q`/`m`), modal de aprobación humana explícita (`[a] Aprobar`, `[e] Editar`, `[d] Descartar`, `[Tab]` alcance proyecto `.agents/skills/` vs global `~/.agents/skills/`), soporte ligero de `DEC 2026`, Kitty Keyboard Protocol, TrueColor, OSC 8/52/9, layout responsivo (`>= 140` cols) y modos `--plain` / `--json`.
2. **Transición y continuidad (`RNF-004`)**: `Ctrl+P` alterna instantáneamente entre Panel y Copiloto conservando el borrador del composer y el estado de sesión; `Enter` en Panel realiza *drill-down* directo al flujo seleccionado.
3. **Intervención sin bloqueo de escritura**: `Enter` encola mensajes al lote actual (`RF-004`); `Up` con composer vacío recupera mensajes encolados (`RF-006`); `Ctrl+G`/`Alt+Enter` ejecuta *steering* inmediato (`RF-005`, `DP-010`); `Ctrl+Space` en Copiloto (y `Space` en Panel) pausa/reanuda sin interferir con la escritura de espacios.
4. **Visibilidad de habilidades, cuotas y alertas A2A**: Cabecera de Copiloto muestra habilidades activas (`RF-015`); Panel muestra `Ctx%` por flujo, resumen `%` de cuotas por proveedor activo (`80%`/`95%`/`429`) y destaca alertas `input_required`/`auth_required` de A2A con salto directo vía `Ctrl+A` (`RF-029`). Cero carpeta `.brisa/` dentro de repositorios (`DP-006`).
5. **Preservación de TTY estándar**: Se respetan `Ctrl+C`, `Ctrl+D`, `Ctrl+Z` y `Ctrl+L`, y se evitan `Ctrl+S`/`Ctrl+Q` (XON/XOFF) y `Ctrl+H`.

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. B: Paleta de comandos (`/comando`) como eje principal | Introduce latencia de escritura en acciones urgentes (pausa o *steering* durante streaming rápido), reduciendo fluidez (`RNF-001`). |
| Alt. C: TUI multipanel fijo (3 columnas simultáneas) | Inusable en `80x24` por truncamiento severo y saturación visual; viola `RNF-005`. |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: El diseño basado en TUI/ANSI dirigido por eventos sin widgets gráficos pesados ni *polling loops* mantiene binario `< 5 MB`, arranque `< 10 ms`, RSS `< 20 MB` y `0%` CPU en reposo.
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: La cola de mensajes (`Enter`), el resumen de turno (`RF-003`) y el *steering* acotado (`DP-010`) evitan reinicios de sesión y reenvíos completos de contexto.
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: Toda aprobación de habilidad (`.agents/skills/<id>/SKILL.md` o `~/.agents/skills/<id>/SKILL.md`) o resolución `input_required`/`auth_required` A2A exige confirmación explícita del usuario; los borradores muestran evidencia trazable y omiten secretos redactados (`DP-013`). Se solicita confirmación única de confianza al abrir repositorios nuevos con `.agents/skills/`.
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: Una máquina de estados de 3 vistas + modal desacopla el renderizado TUI del núcleo y facilita pruebas PTY deterministas en `80x24`.

## 5. Plan de Reversión o Evolución

Si en versiones posteriores a `v1.0` se requiere soporte de paneles divididos en terminales anchos (`>= 160` columnas), la arquitectura de vistas desacopladas permite componer `PANEL` + `COPILOTO` lado a lado como layout opcional manteniendo `80x24` como base obligatoria.

## 6. Adenda UX Dual-Mode (`DP-021`, 2026-12-30)

1. **Simplificación a 2 pestañas de modo**: La barra superior muestra `[1:COPILOTO]` y `[2:AUTÓNOMO]`. La transición instantánea usa `Ctrl+P`, `Alt+1`, `Alt+2` (o clic opcional). `GESTOR DE HABILIDADES` (`Ctrl+K`, con aviso discreto de propuestas pendientes en cabecera) y el detalle de `CUOTAS` (`q`) pasan a modales/overlays bajo demanda.
2. **Jerarquía visual invertida**: `[1:COPILOTO]` prioriza la colaboración en vivo con tokens/cuotas en bloque secundario siempre visible; `[2:AUTÓNOMO]` prioriza el dashboard de 5 etapas + tokens/cuotas con un feed en vivo secundario de comandos y archivos de agentes (`f` filtra al *worker* seleccionado).
3. **Atajos adicionales sin colisiones POSIX/ConPTY**:
   - `Alt+H` en Copiloto: selector de perfil HDD (`Rápido`/`Estándar`/`Profundo`), fase activa y buzón `hammock-inbox`.
   - `Alt+M` en Copiloto (`DIRECTION`): vista matricial en columnas de `05-decision-matrix.json`.
   - `/dispatch` en Copiloto (`DESIGN`): promueve un plan aprobado (`spec_hash`) directo a la cola del Modo Autónomo.
   - `Shift+S` en Autónomo: alterna `supervised` ↔ `auto-land` ejecutando la Compuerta *Pre-Flight*.
   - `f` en Autónomo: alterna el feed de actividad entre toda la flota y el *worker* seleccionado.
   - `Alt+T` en Copiloto y Autónomo (`KB-046`): abre el detalle del checklist vivo de progreso (`update_steps`), complementando la franja compacta `80x24` y el panel lateral `>= 120` cols.
