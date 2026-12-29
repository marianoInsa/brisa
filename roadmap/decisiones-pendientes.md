# Registro de Decisiones Pendientes (`DP-001` a `DP-016`)

Seguimiento operativo de las definiciones abiertas de diseño y producto. Las decisiones marcadas como **Pre-Gate Arquitectónico** deben cerrarse en `Fase 0` (`SPIKE-01..07`) antes de iniciar código de producción en `Fase 1`.

| ID | Pregunta de Diseño / Producto | Hipótesis inicial para v1.0 | Impacto en Spikes / Fases | Límite de cierre | Estado |
|---|---|---|---|---|---|
| **DP-001** | ¿Qué sistemas operativos serán objetivo nativo en v1.0? | Linux y macOS nativos en v1.0; Windows nativo en v1.0 solo si no compromete PTY/watchers ni `OPT-001`. | `SPIKE-01`, `SPIKE-03`, `SPIKE-04`, `Fase 1` | Pre-Gate Arquitectónico | `Abierta` |
| **DP-002** | ¿Qué formato de almacenamiento local usarán sesiones, `usage.jsonl` e índices? | JSONL *append-only* + índice ligero en archivos locales (cero motor SQL pesado). | `SPIKE-01`, `SPIKE-04`, `Fase 1` (`KB-013`) | Pre-Gate Arquitectónico | `Abierta` |
| **DP-003** | ¿Qué nivel de renderizado TUI tendrá v1.0? | ANSI/TUI puro portable desde `80x24` + `--plain`; protocolos gráficos avanzados opcionales en `P1`. | `SPIKE-03`, `SPIKE-07`, `Fase 2` (`KB-015`) | Pre-Gate Arquitectónico | `Abierta` |
| **DP-004** | ¿Cuál será el umbral mínimo de recurrencia para proponer una habilidad? | Mínimo 2–3 ocurrencias en sesiones distintas o 3 correcciones consistentes sobre un patrón similar. | `SPIKE-05`, `SPIKE-07`, `Fase 4` (`KB-026`) | Pre-Fase 4 (`KB-026`) | `Abierta` |
| **DP-005** | ¿Cómo se gestionará la obsolescencia y conflicto entre habilidades activas? | Detección de conflicto previo al aprobar y marca de revisión si una regla no aplica tras N usos. | `SPIKE-05`, `Fase 4` (`KB-026`, `KB-028`) | Pre-Fase 4 (`KB-026`) | `Abierta` |
| **DP-006** | ¿Las habilidades aprendidas serán globales del usuario o por repositorio? | Por repositorio por defecto (`.brisa/skills/`) con opción explícita de promover a globales (`~/.brisa/skills/`). | `SPIKE-05`, `SPIKE-07`, `Fase 4` (`KB-028`) | Pre-Gate Arquitectónico | `Abierta` |
| **DP-007** | ¿Cuál será el modo de aprobación por defecto al iniciar Brisa? | `auto` dentro del workspace (con `/undo` activo y confirmación en red/rutas sensibles/comandos destructivos). | `SPIKE-06`, `SPIKE-07`, `Fase 1` (`KB-014`) | Pre-Gate Arquitectónico | `Abierta` |
| **DP-008** | ¿Qué cuotas y retención por defecto tendrán los snapshots `/undo`? | 30 días de antigüedad, 5 GB totales (1 GB por proyecto), conservando siempre los últimos 5 turnos. | `SPIKE-04`, `Fase 2` (`KB-019`) | Pre-Fase 2 (`KB-019`) | `Abierta` |
| **DP-009** | ¿Cómo se aislarán archivos cuando múltiples agentes vía A2A editen en paralelo? | Asignación disjunta de rutas declarada por tarea y copias/worktrees temporales para subagentes que editan. | `SPIKE-06`, `Fase 3` (`KB-022`) | Pre-Gate Arquitectónico | `Abierta` |
| **DP-010** | ¿Qué ocurre con llamadas de herramientas en curso al hacer redirección inmediata (*steering*)? | Mutaciones atómicas terminan; lecturas pendientes se omiten; comandos largos pasan a background. | `SPIKE-03`, `SPIKE-07`, `Fase 2` (`KB-016`) | Pre-Gate Arquitectónico | `Abierta` |
| **DP-011** | ¿Cómo operará el análisis proactivo de fricción (heurístico vs modelo)? | Heurísticas deterministas continuas (0 tokens) + síntesis de borrador con modelo rápido configurable. | `SPIKE-05`, `Fase 4` (`KB-025`, `KB-027`) | Pre-Fase 4 (`KB-025`) | `Abierta` |
| **DP-012** | ¿Qué métricas mínimas mostrará el Panel Autónomo en pantallas `80x24`? | Estado, etapa, progreso, alertas activas, tokens/costo y tasa de autonomía; detalle ampliado bajo demanda. | `SPIKE-03`, `SPIKE-07`, `Fase 3` (`KB-023`) | Pre-Fase 3 (`KB-023`) | `Abierta` |
| **DP-013** | ¿Cómo se protegerán secretos en sesiones guardadas y trazas de aprendizaje? | Redacción/enmascaramiento básico en logs + almacenamiento local estricto con permisos de usuario (`0600`). | `SPIKE-06`, `KB-009`, `Fase 1` (`KB-013`) | Pre-Gate Arquitectónico | `Abierta` |
| **DP-014** | ¿Qué formato declarativo tendrán las habilidades aprobadas? | Markdown legible por humanos y modelos con frontmatter YAML estructurado (nombre, alcance, evidencia, estado). | `SPIKE-05`, `Fase 4` (`KB-027`, `KB-028`) | Pre-Gate Arquitectónico | `Abierta` |
| **DP-015** | ¿Qué proveedores LLM tendrán adaptador nativo en v1.0? | Anthropic, OpenAI, Google Gemini + adaptador genérico OpenAI-compatible (Ollama, vLLM, DeepSeek, etc.). | `SPIKE-02`, `Fase 1` (`KB-011`) | Pre-Gate Arquitectónico | `Abierta` |
| **DP-016** | ¿Qué alcance de A2A v1.0+ entrará en v1.0 vs Fase 6? | Agent Card + JSON-RPC 2.0 `SendMessage` + streaming SSE (local UDS/loopback + HTTP autenticado) en v1.0; push webhooks en Fase 6. | `SPIKE-06`, `Fase 3` (`KB-020`, `KB-021`), `Fase 6` (`KB-034`) | Pre-Gate Arquitectónico | `Abierta` |

---

## Criterio de Actualización

Cuando se cierre una decisión en `SPIKE-07` o en revisión periódica:
1. Actualizar la columna **Estado** a `Cerrada (v1.0)` o `Cerrada (Definitiva)`.
2. Documentar debajo de la tabla la fecha, decisión tomada y justificación breve.
3. Desbloquear cualquier tarjeta en `Bloqueado` que dependiera de ese `DP-XXX`.
