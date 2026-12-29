# SPIKE-02: Protocolo LLM Multi-Proveedor, Caching y Eficiencia de Tokens

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-02` |
| **Tarjeta Kanban** | `KB-002` |
| **Título** | Protocolo LLM multi-proveedor, caching y eficiencia de tokens |
| **Time-box** | 2 días |
| **Estado** | `Ready` |
| **ADRs que desbloquea** | `ADR-002` |

---

## 1. Pregunta de Decisión

> ¿Cómo diseñar una capa uniforme en Rust para múltiples proveedores LLM (Anthropic, OpenAI, Gemini y OpenAI-compatible) que preserve estabilidad byte-a-byte para *prompt caching*, soporte `/handoff` entre proveedores y minimice consumo de tokens mediante *Read Ledger*, *outlines* y *aged-output folding*?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-003`, `RF-024`, `RF-025`
- **No Funcionales (`RNF`)**: `RNF-013`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-005`, `OPT-006`, `OPT-007`, `OPT-008`, `OPT-009`, `OPT-012`, `OPT-014`, `OPT-016`
- **Decisiones Pendientes (`DP`)**: `DP-015`

## 3. Restricciones No Negociables

1. La serialización de mensajes, definiciones de herramientas e historial previo debe mantenerse estable entre turnos para no invalidar el *prompt cache*.
2. Las notas internas del harness deben añadirse de forma *append-only* al resultado del turno/herramienta sin reescribir historial previo.
3. Cambio limpio de proveedor/modelo (`/handoff`) mediante resumen determinista acotado cuando cambie la familia de proveedor.

## 4. Alternativas a Evaluar

### Alternativa A: Trait `LlmProvider` nativo con modelo canónico de conversación + adaptadores por familia
- **Descripción**: Representación interna única (mensajes, bloques de texto, tool calls/results, thinking opaco) traducida por adaptadores específicos para Anthropic, OpenAI Responses/Chat, Gemini y OpenAI-compatible.
- **Ventajas**: Control total sobre orden de claves JSON, estrategias de caché por proveedor y streaming SSE con un solo pool TLS.
- **Desventajas / Riesgos**: Requiere mantener cada adaptador al día ante cambios de API.

### Alternativa B: Normalización vía proxy/pasarela OpenAI-compatible única
- **Descripción**: Tratar todos los proveedores como endpoints OpenAI Chat Completions (directo o con pasarela local).
- **Ventajas**: Un solo formato de request/response.
- **Desventajas / Riesgos**: Pierde funciones específicas de caché (*cache_control*, *retention*), bloques de razonamiento firmados y particularidades de cada proveedor.

### Alternativa C: Crates SDK de terceros por cada proveedor
- **Descripción**: Importar un crate distinto por cada proveedor LLM.
- **Ventajas**: Menos código de serialización inicial.
- **Desventajas / Riesgos**: Multiplica dependencias transitivas, infla el binario contra `OPT-001` y dificulta garantías uniformes de orden JSON y caché.

## 5. Criterios Ponderados de Evaluación

| Criterio | Peso (%) | Cómo se mide | Alt. A | Alt. B | Alt. C |
|---|---:|---|---:|---:|---:|
| Eficiencia de Tokens y Caching | 35% | Tasa de cache hit y estabilidad JSON | - | - | - |
| Presupuestos Rust / Rendimiento | 25% | Peso en binario y reutilización TLS | - | - | - |
| Fidelidad Multi-Proveedor | 25% | Soporte nativo Anthropic/OpenAI/Gemini/Local | - | - | - |
| Simplicidad (1 Dev + Agentes) | 15% | Facilidad de añadir un nuevo proveedor | - | - | - |
| **Total Ponderado** | **100%** | | **0.0** | **0.0** | **0.0** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Alcance de la PoC**: Diseñar el esquema canónico + serializador JSON determinista con claves ordenadas y probar contra servidores mock SSE el flujo completo (streaming, tool call paralelo, *Read Ledger* SHA-256 y `/handoff` entre dos proveedores).
- **Criterio de éxito de la PoC**: 0 mutaciones de bytes en el prefijo cacheable entre turnos consecutivos y cálculo exacto de tokens/costos en `usage.jsonl`.
- **Evidencia adjunta / notas**: `<Pendiente de ejecución>`

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: `<Pendiente>`
- **Justificación**: `<Pendiente>`
- **Borrador a emitir**: `ADR-002` usando [plantilla-adr.md](../plantillas/plantilla-adr.md).

## 8. Checklist de Cierre (DoD del Spike)

- [ ] Al menos 3 alternativas evaluadas.
- [ ] Tabla ponderada completada.
- [ ] PoC ejecutada con mocks SSE y evidencia de estabilidad de prefijo.
- [ ] Borrador de `ADR-002` redactado.
- [ ] Aprobación humana registrada antes de mover a `Hecho`.
