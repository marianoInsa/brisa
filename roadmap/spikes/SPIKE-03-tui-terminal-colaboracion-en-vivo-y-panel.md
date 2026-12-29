# SPIKE-03: TUI Reactiva, Colaboración en Vivo y Panel Autónomo

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-03` |
| **Tarjeta Kanban** | `KB-003` |
| **Título** | TUI reactiva, colaboración en vivo y Panel Autónomo |
| **Time-box** | 2 días |
| **Estado** | `Ready` |
| **ADRs que desbloquea** | `ADR-003` |

---

## 1. Pregunta de Decisión

> ¿Qué arquitectura de interfaz en terminal permite ofrecer simultáneamente un Modo Copiloto en vivo (con cola de mensajes, *steering* inmediato y pausa), un Panel Autónomo multi-flujo con alertas y un modo texto plano (`--plain`) cumpliendo `0%` CPU en reposo y legibilidad desde `80x24`?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-001`..`RF-008`, `RF-016`..`RF-020`, `RF-023`
- **No Funcionales (`RNF`)**: `RNF-001`, `RNF-004`, `RNF-005`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-001`, `OPT-004`
- **Decisiones Pendientes (`DP`)**: `DP-003`, `DP-010`, `DP-012`

## 3. Restricciones No Negociables

1. `0%` CPU en reposo (redibujado exclusivo ante eventos de teclado, resize, tokens SSE o cambios de estado).
2. La entrada de texto del usuario (composer) nunca debe bloquearse mientras el agente espera red o ejecuta herramientas.
3. Transición instantánea Panel Autónomo ↔ Modo Copiloto conservando historial, scroll y borrador escrito.

## 4. Alternativas a Evaluar

### Alternativa A: `ratatui` + `crossterm` en loop reactivo único (`select!`) + backend `--plain`
- **Descripción**: Motor TUI retenido/inmediato sobre `ratatui` escuchando eventos de terminal y canal de estado del núcleo mediante multiplexación asíncrona.
- **Ventajas**: Layouts adaptativos robustos para `80x24+`, tablas, barras de progreso, paneles divididos y excelente soporte multiplataforma.
- **Desventajas / Riesgos**: Requiere controlar cuidadosamente buffers de scrollback y tamaño en binario.

### Alternativa B: Renderer ANSI directo ligero sin framework de widgets
- **Descripción**: Escritura directa de secuencias ANSI VT100 sobre `crossterm`/`termios`.
- **Ventajas**: Máximo control del scrollback nativo de terminal y mínima huella binaria.
- **Desventajas / Riesgos**: Alto costo de desarrollo y bugs al gestionar layouts complejos como el Panel Autónomo multi-flujo y diálogos de aprobación.

### Alternativa C: Híbrido — Copiloto en flujo inline ANSI + Panel Autónomo en pantalla alterna (`ratatui`)
- **Descripción**: Mantener el chat/Copiloto con scrollback natural o vista inline y conmutar a pantalla alterna solo en el Panel Autónomo y gestor de habilidades.
- **Ventajas**: Combina copy-paste natural en terminal con panel panorámico estructurado.
- **Desventajas / Riesgos**: Mayor complejidad al sincronizar transiciones entre modo inline y pantalla alterna.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| UX Terminal / Baja Fricción | 35% | Fluidez composer, copy-paste, claridad `80x24` | - | - | - |
| Presupuestos Rust / Rendimiento | 25% | 0% idle CPU, latencia de frame, tamaño binario | - | - | - |
| Simplicidad (1 Dev + Agentes) | 25% | Mantenibilidad de vistas y tests PTY | - | - | - |
| Portabilidad | 15% | Comportamiento en terminales Linux/macOS/SSH | - | - | - |
| **Total Ponderado** | **100%** | | **0.0** | **0.0** | **0.0** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: Prototipo con composer activo mientras llegan deltas simulados cada 20 ms, conmutando con una tecla entre vista Copiloto y Panel Autónomo de 4 flujos con 1 alerta.
- **Criterio de éxito de la PoC**: `0%` CPU tras detener el stream, cero pérdida de teclas escritas durante ráfagas y renderizado limpio en `80x24`.
- **Evidencia adjunta / notas**: `<Pendiente de ejecución>`

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: `<Pendiente>`
- **Justificación**: `<Pendiente>`
- **Borrador a emitir**: `ADR-003` usando [plantilla-adr.md](../plantillas/plantilla-adr.md).

## 8. Checklist de Cierre (DoD del Spike)

- [ ] Al menos 3 alternativas evaluadas.
- [ ] Tabla ponderada completada.
- [ ] PoC verificada en terminal `80x24` midiendo CPU en reposo.
- [ ] Borrador de `ADR-003` redactado.
- [ ] Aprobación humana registrada antes de mover a `Hecho`.
