# SPIKE-07: Prototipo UX Terminal y Cierre de `DP-001..016`

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-07` |
| **Tarjeta Kanban** | `KB-007` |
| **Título** | Prototipo UX terminal y cierre de `DP-001..016` |
| **Time-box** | 2 días |
| **Estado** | `Ready` |
| **ADRs que desbloquea** | `ADR-008` y cierre `DP-*` |

---

## 1. Pregunta de Decisión

> ¿Cómo deben organizarse las pantallas, atajos de teclado, alertas (locales y A2A) y flujos de aprobación de habilidades en terminal para minimizar la fricción cognitiva desde `80x24`, y qué definiciones concretas cierran las decisiones pendientes `DP-001..016`?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-001`..`RF-020`, `RF-029`
- **No Funcionales (`RNF`)**: `RNF-001`, `RNF-004`, `RNF-005`
- **Decisiones Pendientes (`DP`)**: `DP-001` a `DP-016`

## 3. Restricciones No Negociables

1. Legibilidad garantizada en terminales `80x24` sin truncamientos críticos ni saturación visual.
2. Acciones frecuentes (encolar, redirigir, pausar, saltar entre Panel y Copiloto, aprobar/descartar habilidad) ejecutables en 1–2 pulsaciones.
3. Cierre explícito de todas las decisiones `DP-*` marcadas como **Pre-Gate Arquitectónico**.

## 4. Alternativas a Evaluar

### Alternativa A: Navegación por modos con barra de estado persistente y atajos de una tecla
- **Descripción**: Barra superior/inferior fija con modo actual (`COPILOTO` / `PANEL` / `HABILIDADES`), alertas pendientes y atajos (`Tab` o `Ctrl+P` para alternar Panel ↔ Copiloto, `Ctrl+S` para steering inmediato, `Enter` para encolar, `Space` para pausar).
- **Ventajas**: Transición instantánea, curva de aprendizaje mínima y alta densidad útil en `80x24`.
- **Desventajas / Riesgos**: Requiere evitar colisiones con atajos estándar de terminal (`Ctrl+C`, `Ctrl+D`, `Ctrl+Z`).

### Alternativa B: Paleta de comandos (`/comando`) como eje principal con paneles modales
- **Descripción**: Interacción guiada principalmente por comandos slash con autocompletado.
- **Ventajas**: Autodescubrible sin memorizar atajos.
- **Desventajas / Riesgos**: Mayor latencia en emergencias (pausa o redirección durante ejecución rápida).

### Alternativa C: TUI multipanel fijo siempre visible (Panel + Copiloto + Habilidades simultáneos)
- **Descripción**: Dividir siempre la pantalla en tres columnas/paneles.
- **Ventajas**: Todo visible sin cambiar de vista.
- **Desventajas / Riesgos**: Inusable en terminales `80x24` o ventanas divididas pequeñas; viola `RNF-005`.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| UX Terminal / Baja Fricción | 40% | Pulsaciones por tarea y claridad en `80x24` | - | - | - |
| Continuidad entre Modos | 25% | Rapidez Panel ↔ Copiloto sin perder contexto | - | - | - |
| Autodescubrimiento | 20% | Facilidad para usuarios nuevos | - | - | - |
| Simplicidad (1 Dev + Agentes) | 15% | Complejidad de implementación TUI | - | - | - |
| **Total Ponderado** | **100%** | | **0.0** | **0.0** | **0.0** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: Elaborar prototipos ASCII `80x24` para: (1) Modo Copiloto con mensaje encolado + pausa, (2) Panel Autónomo con flujo bloqueado por `input_required` A2A, (3) Modal rápido de aprobación de habilidad propuesta con evidencia.
- **Criterio de éxito de la PoC**: Validación humana de los 3 flujos sin ambigüedades de atajos ni pérdida de información clave, y cierre documentado de `DP-*` Pre-Gate en [decisiones-pendientes.md](../decisiones-pendientes.md).
- **Evidencia adjunta / notas**: `<Pendiente de ejecución>`

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: `<Pendiente>`
- **Justificación**: `<Pendiente>`
- **Borrador a emitir**: `ADR-008` usando [plantilla-adr.md](../plantillas/plantilla-adr.md).

## 8. Checklist de Cierre (DoD del Spike)

- [ ] Al menos 3 alternativas evaluadas.
- [ ] Tabla ponderada completada.
- [ ] Prototipos ASCII `80x24` validados por el propietario humano.
- [ ] Decisiones `DP-*` Pre-Gate Arquitectónico cerradas en [decisiones-pendientes.md](../decisiones-pendientes.md).
- [ ] Borrador de `ADR-008` redactado.
