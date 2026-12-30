# Fase 4: Motor de Aprendizaje Proactivo y Habilidades

| Campo | Valor |
|---|---|
| **Objetivo** | Construir el Pilar 2 (Motor de Aprendizaje Proactivo) para convertir fricciones recurrentes en habilidades reutilizables con aprobación humana explícita y métricas de evolución. |
| **Prerequisito (Entrada)** | `Fase 3` completada (`KB-020..024` en `Hecho`) y decisiones `DP-004`, `DP-005`, `DP-006`, `DP-011`, `DP-014` cerradas. |
| **Gate de Salida** | El sistema analiza sesiones pasadas y activas, propone habilidades solo ante patrones recurrentes, exige aprobación humana y refleja su impacto en el Panel. |

---

## Alcance de la Fase

- **Requisitos**: `RF-009`..`RF-015`, `RF-021`, `RF-022`, `RF-036`, `RF-037`, `RNF-002`, `RNF-003`, `RNF-006`.
- **Criterios vinculados**: `CA-003`, `CA-004`, `CA-005`, `CA-006`, `CA-016`.

---

## Tarjetas Kanban de la Fase

| ID | Título | Clase de Servicio | Requisitos / Optimizaciones | Criterios de Salida |
|---|---|---|---|---|
| **KB-025** | Analizador retrospectivo de sesiones locales para detectar secuencias confusión→corrección | `Feature P0` | `RF-009`, `RF-011`, `RNF-006` | Análisis offline sobre historial local identificando episodios de error/redirección/pausa seguidos de corrección humana sin enviar datos fuera. |
| **KB-026** | Monitor continuo en vivo y filtro anti-sobreaprendizaje (recurrencia, deduplicación, conflictos) | `Feature P0` | `RF-010`, `RF-011`, `RNF-002`, `CA-003` | Detección en sesiones activas respetando umbral de recurrencia, descartando correcciones únicas y detectando contradicciones con reglas vigentes. |
| **KB-027** | Generador de borradores con evidencia trazable y flujo de aprobación humana explícita | `Feature P0` | `RF-012`, `RF-013`, `RNF-003`, `CA-004` | Borrador claro con resumen del problema y enlaces a sesiones origen; flujo rápido aprobar/editar/descartar; cero activación silenciosa. |
| **KB-028** | Gestor centralizado de habilidades en terminal e indicador de habilidades activas en sesión | `Feature P0` | `RF-014`, `RF-015`, `RNF-003`, `CA-006` | CRUD completo en terminal (listar, inspeccionar, editar, activar/desactivar, eliminar) y visibilidad constante de habilidades activas por sesión. |
| **KB-029** | Métricas evolutivas y operativas integradas en el Panel Autónomo | `Feature P0` | `RF-021`, `RF-022`, `CA-005` | Panel muestra tasa sin intervención, frecuencia de correcciones, efectividad de habilidades, latencia y tokens cacheados/costo. |
| **KB-041** | Escalamiento determinístico de reglas (`RatchetEscalator` 3 niveles con HITL) y Habilidades de Verificación locales (`verify-*` `SKILL.md`) | `Feature P0` | `RF-036`, `RF-037`, `CA-016` | Escalera *Cleanup Order* → regla estática/test de contrato → `SKILL.md` siempre con aprobación humana (`RF-013`), ciclo de memoria `reflect`/`ruminate`/`meditate`, higiene de comentarios hacia reglas estáticas, más soporte declarativo `verify-*` con mapa particionado `references/features/*.md`, `doctor`, *Proof Bar*, `/verify maintain`, *pinning* SHA-256 y subprocesos externos aislados (`ADR-010`). |

---

## Riesgos de la Fase y Mitigación

- **Riesgo**: Ruido excesivo por propuestas irrelevantes (sobreaprendizaje). **Mitigación**: pruebas con trazas sintéticas en `KB-026` exigiendo 0 falsos positivos en correcciones únicas.
- **Riesgo**: Reglas aprendidas opacas para el usuario. **Mitigación**: cada habilidad muestra evidencia de origen (`RNF-003`) y puede desactivarse en 1 paso.
