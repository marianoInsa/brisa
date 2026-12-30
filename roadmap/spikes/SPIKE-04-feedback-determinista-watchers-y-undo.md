# SPIKE-04: Feedback Determinista, Watchers Nativos, Sesiones y `/undo`

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-04` |
| **Tarjeta Kanban** | `KB-004` |
| **Título** | Feedback determinista, watchers nativos, sesiones y `/undo` |
| **Time-box** | 1–2 días |
| **Estado** | `Backlog` |
| **ADRs que desbloquea** | `ADR-004` |

---

## 1. Pregunta de Decisión

> ¿Cómo implementar un bus de eventos interno con *Change Observer* (watcher nativo + fallback), chequeos sintácticos *parse-only* acotados, sesiones *append-only* y snapshots locales para `/undo`/`/restore` sin tocar el `.git` del usuario ni consumir CPU en reposo?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-024`
- **No Funcionales (`RNF`)**: `RNF-006`, `RNF-009`, `RNF-012`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-004`, `OPT-010`, `OPT-011`, `OPT-013`, `OPT-014`
- **Decisiones Pendientes (`DP`)**: `DP-001`, `DP-002`, `DP-008`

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
| Seguridad y Privacidad | 25% | Cero alteración `.git`, chequeos *parse-only* | - | - | - |
| Presupuestos Rust / Rendimiento | 25% | Latencia de snapshot, 0% idle CPU | - | - | - |
| Eficiencia de Tokens | 25% | Precisión de *stale reads* y notas acotadas | - | - | - |
| Simplicidad (1 Dev + Agentes) | 25% | Robustez ante crashes y pocos edge cases | - | - | - |
| **Total Ponderado** | **100%** | | **0.0** | **0.0** | **0.0** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: Ejecutar un ciclo completo de edición → chequeo *parse-only* → modificación externa detectada (*stale read*) → `/undo` → `/redo` sobre un repositorio de prueba con cambios previos sin commitear.
- **Criterio de éxito de la PoC**: Restauración bit-a-bit del estado previo sin alterar `git status` ni `.git/index` del proyecto.
- **Evidencia adjunta / notas**: `<Pendiente de ejecución>`

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: `<Pendiente>`
- **Justificación**: `<Pendiente>`
- **Borrador a emitir**: `ADR-004` usando [plantilla-adr.md](../plantillas/plantilla-adr.md).

## 8. Checklist de Cierre (DoD del Spike)

- [ ] Al menos 3 alternativas evaluadas.
- [ ] Tabla ponderada completada.
- [ ] PoC ejecutada verificando integridad de `.git` del proyecto.
- [ ] Borrador de `ADR-004` redactado.
- [ ] Aprobación humana registrada antes de mover a `Hecho`.
