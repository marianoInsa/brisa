# SPIKE-01: Arquitectura Rust, Workspace y Presupuestos CI

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-01` |
| **Tarjeta Kanban** | `KB-001` |
| **Título** | Arquitectura Rust, workspace y presupuestos CI |
| **Time-box** | 2–3 días |
| **Estado** | `Ready` |
| **ADRs que desbloquea** | `ADR-001` |

---

## 1. Pregunta de Decisión

> ¿Qué estructura de workspace Cargo, modelo de concurrencia asíncrona, stack HTTP/TLS y perfil de compilación permiten cumplir simultáneamente `OPT-001..004` (`< 5 MB` binario, `< 10 ms` arranque, `< 20 MB` RSS, `0%` CPU en reposo) manteniendo simplicidad para un desarrollador y agentes?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-023`
- **No Funcionales (`RNF`)**: `RNF-010`, `RNF-011`, `RNF-013`, `RNF-014`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-001`, `OPT-002`, `OPT-003`, `OPT-004`, `OPT-014`
- **Decisiones Pendientes (`DP`)**: `DP-001`, `DP-002`

## 3. Restricciones No Negociables

1. Binario *release stripped* `< 5 MB` (meta `< 3 MB`) sin runtimes embebidos pesados.
2. Arranque en frío `< 10 ms`, RSS en reposo `< 20 MB` y `0%` CPU en reposo.
3. Sin dependencias de sistema frágiles (evaluar `rustls` vs TLS nativo).

## 4. Alternativas a Evaluar

### Alternativa A: Workspace multi-crate con `tokio` (features mínimas) + `hyper`/`ureq` + `rustls`
- **Descripción**: Separar `brisa-core`, `brisa-llm`, `brisa-a2a`, `brisa-learn`, `brisa-tui` y binario `brisa` usando `tokio` solo con `rt`, `net`, `io-util`, `sync`, `time` y `macros`.
- **Ventajas**: Ecosistema maduro para SSE, servidor HTTP A2A, watchers y PTY en un solo modelo async.
- **Desventajas / Riesgos**: Riesgo de inflar el binario si se activan features innecesarias o crates pesados.

### Alternativa B: Runtime ligero (`smol` / `async-io`) o event-loop propio con `mio` + `ureq`
- **Descripción**: Núcleo síncrono/event-loop sobre `mio`/`polling` con hilos acotados para HTTP streaming y procesos.
- **Ventajas**: Huella binaria y tiempo de compilación potencialmente menores.
- **Desventajas / Riesgos**: Mayor esfuerzo manual para cancelar streams SSE, multiplexar TUI + servidor A2A + watchers.

### Alternativa C: Monolito modular de un solo crate con `tokio` mínimo
- **Descripción**: Un solo `Cargo.toml` con módulos internos bien delimitados antes de extraer crates.
- **Ventajas**: Cero fricción inicial entre módulos y compilación incremental más simple al comienzo.
- **Desventajas / Riesgos**: Menor aislamiento de dependencias opcionales y fronteras menos estrictas entre capas.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| Presupuestos Rust / Rendimiento | 35% | Binario MB, cold start ms, RSS MB, 0% idle CPU | - | - | - |
| Simplicidad (1 Dev + Agentes) | 25% | Claridad de fronteras, tiempo de build y tests | - | - | - |
| Soporte A2A / Streaming SSE | 25% | Facilidad para HTTP/SSE cliente + servidor | - | - | - |
| Portabilidad (Linux/macOS) | 15% | Compilación limpia sin librerías C externas | - | - | - |
| **Total Ponderado** | **100%** | | **0.0** | **0.0** | **0.0** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: Compilar un binario mínimo desechable con cliente/servidor HTTP+SSE y loop de eventos en terminal aplicando `opt-level="z"`, `lto=true`, `codegen-units=1`, `panic="abort"`, `strip=true`.
- **Criterio de éxito de la PoC**: Medir tamaño `< 3.5 MB`, `brisa --version` `< 10 ms`, RSS `< 20 MB` y `0%` CPU en reposo tras 10 segundos sin eventos.
- **Evidencia adjunta / notas**: `<Pendiente de ejecución>`

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: `<Pendiente>`
- **Justificación**: `<Pendiente>`
- **Borrador a emitir**: `ADR-001` usando [plantilla-adr.md](../plantillas/plantilla-adr.md).

## 8. Checklist de Cierre (DoD del Spike)

- [ ] Al menos 3 alternativas evaluadas con mediciones reales.
- [ ] Tabla ponderada completada.
- [ ] PoC ejecutada con métricas registradas de binario, arranque, RSS e idle CPU.
- [ ] Borrador de `ADR-001` redactado.
- [ ] Aprobación humana registrada antes de mover a `Hecho`.
