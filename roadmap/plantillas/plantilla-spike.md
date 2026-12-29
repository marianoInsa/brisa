# Plantilla de Spike de Investigación (`SPIKE-XX`)

> Usar esta plantilla para toda investigación técnica o de UX antes de comprometer crates, protocolos o estructuras de datos irreversibles.

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-XX` |
| **Tarjeta Kanban** | `KB-XXX` |
| **Título** | `<Nombre corto orientado a decisión>` |
| **Time-box** | `<X días / horas>` |
| **Estado** | `Backlog` \| `Ready` \| `En Investigación` \| `En Revisión` \| `Cerrado` |
| **ADRs que desbloquea** | `ADR-XXX` |

---

## 1. Pregunta de Decisión

> Redactar la pregunta concreta que este spike debe responder, evitando formularla como una tarea de implementación.

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `<Listar IDs exactos>`
- **No Funcionales (`RNF`)**: `<Listar IDs exactos>`
- **Optimizaciones / Presupuestos (`OPT`)**: `<Listar IDs exactos>`
- **Decisiones Pendientes (`DP`)**: `<Listar IDs exactos, si aplica>`

## 3. Restricciones No Negociables

1. `<Ej.: Cumplir presupuestos OPT-001..004 (binario < 5 MB, arranque < 10 ms, RSS < 20 MB, 0% idle CPU).>`
2. `<Ej.: Mantener aislamiento estricto de credenciales y ejecución segura.>`
3. `<Ej.: Mantenimiento viable por 1 desarrollador asistido por agentes.>`

## 4. Alternativas a Evaluar

> Evaluar al menos 3 alternativas reales sin sesgo previo, documentando pros, contras y supuestos.

### Alternativa A: `<Nombre>`
- **Descripción**:
- **Ventajas**:
- **Desventajas / Riesgos**:

### Alternativa B: `<Nombre>`
- **Descripción**:
- **Ventajas**:
- **Desventajas / Riesgos**:

### Alternativa C: `<Nombre>`
- **Descripción**:
- **Ventajas**:
- **Desventajas / Riesgos**:

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| Presupuestos Rust / Rendimiento | 25% | Impacto en binario, arranque, RSS e idle CPU | - | - | - |
| Eficiencia de Tokens | 25% | Ahorro en caché, turnos y tamaño de contexto | - | - | - |
| UX Terminal / Baja Fricción | 20% | Fluidez, latencia percibida y legibilidad `80x24` | - | - | - |
| Seguridad y Privacidad | 15% | Superficie de riesgo, aislamiento y verificabilidad | - | - | - |
| Simplicidad (1 Dev + Agentes) | 15% | Complejidad de código, tests y mantenimiento | - | - | - |
| **Total Ponderado** | **100%** | | **0.0** | **0.0** | **0.0** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: `<Experimento acotado o prototipo desechable que valida la hipótesis crítica>`
- **Criterio de éxito de la PoC**: `<Métrica o comportamiento observable esperado>`
- **Evidencia adjunta / notas**: `<Pendiente de ejecución>`

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: `<Pendiente>`
- **Justificación**: `<Pendiente>`
- **Riesgos residuales y mitigación**: `<Pendiente>`

## 8. Checklist de Cierre (DoD del Spike)

- [ ] Al menos 3 alternativas evaluadas con evidencia o mediciones reales.
- [ ] Tabla ponderada completada.
- [ ] PoC mínima ejecutada y resultados registrados.
- [ ] Borrador de `ADR-XXX` redactado usando la [plantilla de ADR](plantilla-adr.md).
- [ ] Revisión y aprobación humana registrada antes de mover a `Hecho`.
