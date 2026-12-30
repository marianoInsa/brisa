# SPIKE-02: Protocolo LLM Multi-Proveedor, Caching y Eficiencia de Tokens

| Campo | Valor |
|---|---|
| **ID** | `SPIKE-02` |
| **Tarjeta Kanban** | `KB-002` |
| **Título** | Protocolo LLM multi-proveedor, caching y eficiencia de tokens |
| **Time-box** | 2 días |
| **Estado** | `Cerrado` |
| **ADRs que desbloquea** | `ADR-002` |

---

## 1. Pregunta de Decisión

> ¿Cómo diseñar una capa uniforme en Rust para múltiples proveedores LLM (Anthropic, OpenAI, Gemini y OpenAI-compatible) que preserve estabilidad byte-a-byte para *prompt caching*, soporte `/handoff` entre proveedores y minimice consumo de tokens mediante *Read Ledger*, *outlines* y *aged-output folding*?

## 2. Requisitos Vinculados

- **Funcionales (`RF`)**: `RF-003`, `RF-022`, `RF-024`, `RF-025`
- **No Funcionales (`RNF`)**: `RNF-013`
- **Optimizaciones / Presupuestos (`OPT`)**: `OPT-005`, `OPT-006`, `OPT-007`, `OPT-008`, `OPT-009`, `OPT-012`, `OPT-014`, `OPT-016`
- **Decisiones Pendientes (`DP`)**: `DP-002`, `DP-010`, `DP-012`, `DP-013`, `DP-015` (cerradas)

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
| Eficiencia de Tokens y Caching | 35% | Tasa de *cache hit* y estabilidad JSON byte-a-byte | 5.0 | 2.0 | 3.0 |
| Presupuestos Rust / Rendimiento | 25% | Peso en binario (`< 5 MB`) y reutilización pool TLS | 5.0 | 4.0 | 1.0 |
| Fidelidad Multi-Proveedor | 25% | Soporte nativo Anthropic/OpenAI/Gemini/Local + cuotas | 5.0 | 2.0 | 4.0 |
| Simplicidad (1 Dev + Agentes) | 15% | Facilidad de añadir/mantener un proveedor | 3.0 | 5.0 | 3.0 |
| **Total Ponderado** | **100%** | **Sobre 5.00** | **4.70** | **2.95** | **2.75** |

## 6. Prueba de Concepto (PoC) Mínima Verificable

- **Arquitectura definida en `brisa-llm`**:
  - **Modelo canónico y `trait LlmProvider`**: `CanonicalRequest` (`stable_prefix` + `ephemeral_tail`), `CanonicalMessage`, `ContentBlock` (`Text`, `Thinking` opaco con firma/familia, `ToolUse`, `ToolResult`) y 4 adaptadores nativos sobre un pool único `hyper` + `rustls` (Anthropic, OpenAI Responses+Chat, Gemini, OpenAI-compatible con perfiles declarativos).
  - **Serialización JSON determinista (`OPT-005`)**: claves ordenadas con `BTreeMap` (prohibido `HashMap` / `preserve_order`), prefijo inmutable *append-only*, digest `prefix_hash` y *cache warming* selectivo solo cuando el ahorro neto calculado es estrictamente positivo.
  - **Cuotas pasivas (`DP-012`, `DP-015`)**: extracción de headers HTTP de rate-limit hacia `ProviderQuotaSnapshot` (`rpm_pct`, `tpm_pct`, `reset_at`, `source`) sin requests extra.
  - **Integridad en *steering* (`DP-010`)**: cancelación SSE por `CancellationToken`, conclusión de mutaciones atómicas iniciadas, síntesis de `ToolResult` compactos válidos (`[skipped: user steering]` / `[moved to bg: job_id=<id>]`) por cada `tool_use_id` interrumpido y anexado *append-only*.
  - **`/handoff` y optimización de contexto (`OPT-006..009`, `DP-013`)**: traspaso entre familias acotado `<= 60 KB` (~15k tokens) sanitizado con el redactor determinista (`[REDACTED:<tipo>:<hash4>]`); núcleo mínimo de 5 tools con carga diferida; *Read Ledger* SHA-256; *outlines* léxicos; *aged-output folding* y compactación automática.
- **Alcance de la PoC**: Ejecutar contra servidores mock HTTP/SSE locales en `hyper` las 5 verificaciones (estabilidad `prefix_hash`, integridad de `ToolResult` en *steering*, hit de *Read Ledger*, `/handoff` <= 60 KB sanitizado y extracción de headers de cuota hacia `usage-YYYY-MM.jsonl`).
- **Criterio de éxito de la PoC**: 0 mutaciones de bytes en el prefijo cacheable entre turnos consecutivos, 100% de `tool_use_id` emparejados tras *steering* y cálculo exacto de cuotas/tokens.
- **Evidencia adjunta / notas**: **Verificada empíricamente (`2026-12-29`, `rustc 1.101.0`, `brisa-poc --poc-llm`)** sobre servidor mock `hyper` HTTP/SSE local: `POC_LLM_OK: prefix_stable=true tool_results=3 rpm_used_pct=38.0%`, estabilidad `sha256` byte-a-byte con `BTreeMap`, síntesis de 3 `ToolResult` válidos en *steering*, hit de *Read Ledger* SHA-256 y redacción HMAC-SHA256 `<= 60 KB` en `/handoff`.

## 7. Hallazgos y Recomendación

- **Alternativa recomendada**: **Alternativa A** — `trait LlmProvider` nativo con modelo canónico de conversación y 4 adaptadores por familia sobre `hyper` + `rustls` (`4.70 / 5.00`).
- **Justificación**: Garantiza estabilidad byte-a-byte del prefijo JSON para *prompt caching* (`OPT-005`), soporte nativo de cuotas por headers (`DP-012`), integridad de *steering* (`DP-010`) y cero bloat de SDKs externos (`OPT-001`).
- **Borrador emitido**: [ADR-002](../adrs/ADR-002-protocolo-llm-multiproveedor-y-eficiencia-tokens.md) (`Estado: Propuesto`).

## 8. Checklist de Cierre (DoD del Spike)

- [x] Al menos 3 alternativas evaluadas.
- [x] Tabla ponderada completada (`4.70 / 5.00` para Alt. A).
- [x] PoC ejecutada con mocks SSE tras instalar `rustup` y evidencia de estabilidad de prefijo (`prefix_stable=true`, `tool_results=3`, `rpm_used_pct=38.0%`).
- [x] Borrador de `ADR-002` redactado usando la [plantilla de ADR](../plantillas/plantilla-adr.md).
- [x] Aprobación humana registrada antes de mover a `Hecho`.
