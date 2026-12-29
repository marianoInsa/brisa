# SPIKE-05: Motor de Aprendizaje Proactivo y Gestión de Habilidades

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-05` |
| **Tarjeta Kanban** | `KB-005` |
| **Título** | Motor de aprendizaje proactivo y gestión de habilidades |
| **Time-box** | 2 días |
| **Estado** | `Backlog` |
| **ADRs que desbloquea** | `ADR-005` |

---

## 1. Pregunta de Decisión

> ¿Cómo detectar de forma precisa patrones recurrentes de *confusión del agente → corrección humana* en sesiones pasadas y activas, sintetizar borradores de habilidades trazables sin generar sobreaprendizaje y medir su efectividad tras aprobación humana?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-009`..`RF-015`, `RF-021`, `RF-022`
- **No Funcionales (`RNF`)**: `RNF-002`, `RNF-003`, `RNF-006`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-005`, `OPT-016`
- **Decisiones Pendientes (`DP`)**: `DP-004`, `DP-005`, `DP-006`, `DP-011`, `DP-014`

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
| Prevención de Sobreaprendizaje | 30% | Tasa de falsos positivos en correcciones únicas | - | - | - |
| Eficiencia de Tokens | 25% | Tokens extra consumidos por análisis | - | - | - |
| Trazabilidad y UX | 25% | Claridad del borrador y evidencia en 1 pantalla | - | - | - |
| Simplicidad (1 Dev + Agentes) | 20% | Facilidad de prueba con trazas sintéticas | - | - | - |
| **Total Ponderado** | **100%** | | **0.0** | **0.0** | **0.0** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: Procesar un conjunto de 10 sesiones simuladas (7 con correcciones puntuales distintas y 3 con el mismo patrón repetido de fricción→corrección).
- **Criterio de éxito de la PoC**: Generar exactamente 1 borrador de habilidad para el patrón repetido con enlaces a los 3 episodios, y 0 propuestas para las correcciones únicas.
- **Evidencia adjunta / notas**: `<Pendiente de ejecución>`

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: `<Pendiente>`
- **Justificación**: `<Pendiente>`
- **Borrador a emitir**: `ADR-005` usando [plantilla-adr.md](../plantillas/plantilla-adr.md).

## 8. Checklist de Cierre (DoD del Spike)

- [ ] Al menos 3 alternativas evaluadas.
- [ ] Tabla ponderada completada.
- [ ] PoC ejecutada sobre trazas sintéticas con métricas de precisión.
- [ ] Borrador de `ADR-005` redactado.
- [ ] Aprobación humana registrada antes de mover a `Hecho`.
