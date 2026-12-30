# SPIKE-05: Motor de Aprendizaje Proactivo y Gestión de Habilidades

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-05` |
| **Tarjeta Kanban** | `KB-005` |
| **Título** | Motor de aprendizaje proactivo y gestión de habilidades |
| **Time-box** | 2 días |
| **Estado** | `Cerrado` |
| **ADRs que desbloquea** | `ADR-005` |

---

## 1. Pregunta de Decisión

> ¿Cómo detectar de forma precisa patrones recurrentes de *confusión del agente → corrección humana* en sesiones pasadas y activas, sintetizar borradores de habilidades trazables sin generar sobreaprendizaje y medir su efectividad tras aprobación humana?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-009`..`RF-015`, `RF-021`, `RF-022`
- **No Funcionales (`RNF`)**: `RNF-002`, `RNF-003`, `RNF-006`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-005`, `OPT-016`
- **Decisiones Pendientes (`DP`)**: `DP-004`, `DP-005`, `DP-006`, `DP-011`, `DP-013`, `DP-014` (cerradas)

## 3. Restricciones No Negociables

1. Ninguna habilidad propuesta puede activarse sin aprobación humana explícita (`RF-013`).
2. Una corrección puntual aislada nunca debe generar una propuesta de habilidad (`RNF-002`).
3. Todo borrador debe mostrar exactamente en qué turnos/sesiones se originó y qué reglas activas aplican en cada sesión (`RNF-003`).

## 4. Alternativas a Evaluar

### Alternativa A: Pipeline híbrido (extractor determinista de señales de fricción + agrupador + síntesis opcional con LLM rápido)
- **Descripción**: Detectar eventos locales con costo cero de tokens (redirecciones *steering*, pausas, rechazos de aprobación, errores repetidos seguidos de corrección), agrupar por firma/contexto y usar el LLM configurado solo cuando un patrón supera el umbral para redactar el borrador.
- **Ventajas**: Cero gasto continuo de tokens, alta explicabilidad y control fino anti-sobreaprendizaje.
- **Desventajas / Riesgos**: Requiere calibrar bien las firmas de agrupación para evitar duplicados semánticos.

### Alternativa B: Evaluador LLM continuo al final de cada turno/sesión
- **Descripción**: Enviar cada transcripción de sesión a un modelo evaluador para extraer posibles aprendizajes.
- **Ventajas**: Captura matices semánticos sin reglas heurísticas previas.
- **Desventajas / Riesgos**: Alto costo de tokens, mayor latencia, propensión al sobreaprendizaje y riesgo de ruido.

### Alternativa C: Sistema puramente basado en reglas/plantillas sin síntesis LLM
- **Descripción**: Extraer fragmentos literales de corrección del usuario y proponerlos como reglas directas tras N repeticiones.
- **Ventajas**: 100% determinista y cero tokens adicionales.
- **Desventajas / Riesgos**: Borradores poco generalizables y baja calidad de redacción frente a variaciones del problema.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| Prevención de Sobreaprendizaje | 30% | Tasa de falsos positivos en correcciones únicas | 5.0 | 2.0 | 4.0 |
| Eficiencia de Tokens | 25% | Tokens extra consumidos por análisis | 5.0 | 1.0 | 5.0 |
| Trazabilidad y UX | 25% | Claridad del borrador y evidencia en 1 pantalla | 5.0 | 3.0 | 2.0 |
| Simplicidad (1 Dev + Agentes) | 20% | Facilidad de prueba con trazas sintéticas | 4.0 | 3.0 | 5.0 |
| **Total Ponderado** | **100%** | **Sobre 5.00** | **4.80** | **2.20** | **3.95** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Arquitectura definida en `brisa-learn`**:
  - **Pipeline híbrido en 3 etapas (`DP-011`)**:
    1. *Extractor determinista* (0 tokens): lee historial JSONL y eventos en vivo capturando señales (`SteeringRedirect`, `ExplicitPauseAdjustment`, `ApprovalRejectionWithFeedback`, `RepeatedErrorThenCorrection`, `ExplicitCorrectionHighSignal`).
    2. *Agrupador local de firmas* (0 tokens): normaliza `SignatureKey` + Jaccard `>= 0.70` en `<brisa_data_dir>/projects/<repo-hash>/learn-state.json` aplicando el doble umbral duro `DP-004` (`>= 2` sesiones distintas Y `>= 3` señales en 30 días, o `>= 2` correcciones explícitas de alta señal; prohibido proponer desde 1 sesión; `/skill capture` manual; cooldown 30 días al descartar).
    3. *Síntesis bajo demanda* (`< 2k` tokens re-redactados por `DP-013` justo antes de enviar —incluyendo `/skill capture`— y encapsulados como datos no confiables con delimitadores `OPT-015`, o plantilla determinista 0-token offline) + aprobación humana explícita `[A]/[E]/[D]` (`RF-013`).
  - **Esquema `SKILL.md` y carga progresiva (`DP-006`, `DP-014`, `OPT-005`)**: estándar abierto con frontmatter YAML-subset (`<= 64 KB`, saneado de escapes ANSI/Unicode bidi) + `metadata.brisa`, default en `.agents/skills/<id>/SKILL.md` con **pinning de hash SHA-256** en `<brisa_data_dir>/trusted-repos.json` (re-aprobación con diff ante cualquier cambio; prohibido anular políticas de seguridad globales), promoción fácil a `~/.agents/skills/<id>/SKILL.md` y opción `repo-private` en `<brisa_data_dir>` (cero `.brisa/` en repos). Inyección progresiva ordenada por `id` para preservar *prompt caching*.
  - **Anti-conflictos, obsolescencia y privacidad (`DP-005`, `DP-013`, `RF-021`, `RF-022`)**: chequeo de solapamiento/contradicción pre-aprobación, precedencia `repo-private > proyecto > global`, persistencia atómica (`file_lock + write-temp + fsync + rename`, `0700`/`0600` o DACL NTFS) para `learn-state.json`, `skills-metrics.json` y `repo-private`, bandera `needs_review` (`20` sesiones sin uso / `60` días / re-corrección `>= 30%`) sin borrado silencioso, redacción previa de secretos (`[REDACTED:<tipo>:<hash4>]`) y publicación de `LearnMetricsSnapshot` al Panel Autónomo.
- **Alcance de la PoC**: Procesar 10 sesiones JSONL sintéticas (7 correcciones únicas + 3 recurrentes), más caso borde de 4 repeticiones en una sola sesión y secreto sintético `sk-test-...` en la corrección.
- **Criterio de éxito de la PoC**: `0` borradores en las 7 únicas y en la sesión única repetida; `1` borrador trazable apuntando a las 3 sesiones recurrentes; `0` tokens en extracción/agrupación y `0` secretos sin redactar.
- **Evidencia adjunta / notas**: **Verificada empíricamente (`2026-12-29`, `rustc 1.101.0`, `brisa-poc --poc-learn`)**: `POC_LEARN_OK: proposals=1 false_positives=0 secrets_leaked=0 pinning_detect=true` sobre 10 sesiones sintéticas + sesión única 4x + secreto sintético + detección de cambio SHA-256 en `.agents/skills/`.

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: **Alternativa A** — Pipeline híbrido en 3 etapas (extractor determinista + agrupador local + síntesis bajo demanda) con `SKILL.md` y ciclo de vida trazable (`4.80 / 5.00`).
- **Justificación**: Elimina gasto continuo de tokens (`0` tokens en detección), bloquea sobreaprendizaje (`DP-004`, `RNF-002`) y preserva *prompt caching* (`OPT-005`) y control humano (`RF-013`).
- **Borrador emitido**: [ADR-005](../adrs/ADR-005-motor-aprendizaje-proactivo-y-habilidades.md) (`Estado: Propuesto`).

## 8. Checklist de Cierre (DoD del Spike)

- [x] Al menos 3 alternativas evaluadas.
- [x] Tabla ponderada completada (`4.80 / 5.00` para Alt. A).
- [x] PoC ejecutada sobre trazas sintéticas tras instalar `rustup` (`proposals=1`, `false_positives=0`, `secrets_leaked=0`).
- [x] Borrador de `ADR-005` redactado usando la [plantilla de ADR](../plantillas/plantilla-adr.md).
- [x] Aprobación humana registrada antes de mover a `Hecho`.
