# ADR-002: Protocolo LLM Multi-Proveedor Nativo, Serialización Determinista y Eficiencia de Contexto

| Campo | Valor |
|---|---|
| **ID** | `ADR-002` |
| **Fecha** | `2026-12-29` |
| **Estado** | `Aprobado` |
| **Spike origen** | `SPIKE-02` (`KB-002`) |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Brisa debe operar con múltiples proveedores LLM (Anthropic, OpenAI, Google Gemini y endpoints OpenAI-compatible locales o remotos) directamente desde terminal, manteniendo costos y consumo de tokens acotados mediante *prompt caching* efectivo, reutilización de conexiones TLS, redirección en vivo (*steering*) sin corromper turnos y traspaso limpio (`/handoff`) entre proveedores.

Esta decisión responde a `RF-003`, `RF-022`, `RF-024`, `RF-025`, `RNF-013`, las optimizaciones `OPT-005`, `OPT-006`, `OPT-007`, `OPT-008`, `OPT-009`, `OPT-012`, `OPT-014`, `OPT-016`, y las decisiones cerradas `DP-002`, `DP-010`, `DP-012`, `DP-013` y `DP-015`.

## 2. Decisión Tomada

1. **Modelo canónico y `trait LlmProvider` en `brisa-llm`**: Adoptar una representación canónica interna de conversación (`CanonicalRequest`, `CanonicalMessage`, `ContentBlock`, `StreamEvent`) y 4 adaptadores nativos (`Anthropic`, `OpenAI Responses+Chat`, `Gemini`, `OpenAI-compatible` con perfiles declarativos) sobre el pool único `hyper` + `rustls` definido en `ADR-001`, sin SDKs de terceros.
2. **Serialización JSON determinista y caching por familia (`OPT-005`)**: Garantizar orden determinista de claves mediante `BTreeMap` en toda estructura JSON enviada al LLM y separación estricta entre prefijo estable (*append-only*) y cola efímera. Aplicar estrategias nativas de caching por familia (`cache_control` en Anthropic, `prompt_cache_key` en OpenAI, *implicit/context caching* en Gemini, y preservación de prefijo *KV-cache* en locales), habilitando *cache warming* selectivo únicamente cuando el ahorro neto calculado sea estrictamente positivo.
3. **Extracción pasiva de cuotas y protocolo de *steering* (`DP-010`, `DP-012`, `DP-015`)**: Extraer headers HTTP de rate-limit en cada respuesta hacia `ProviderQuotaSnapshot` sin requests extra. Ante redirección en vivo (*steering*), sintetizar `ToolResult` compactos válidos (`[skipped: user steering]` / `[moved to bg: ...]`) para cada `tool_use_id` interrumpido antes de añadir la nueva instrucción del usuario.
4. **Traspaso `/handoff` y optimización de contexto (`OPT-006..009`, `DP-013`)**: Implementar `/handoff` entre familias mediante resumen determinista acotado `<= 60 KB` (~15k tokens) sanitizado con el redactor `DP-013`. Mantener un núcleo mínimo de 5 herramientas con carga diferida, *Read Ledger* por SHA-256 + metadatos, *outlines* léxicos ligeros, *aged-output folding* y compactación automática por ventana/costo.

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. B: Normalización vía pasarela/formato único OpenAI-compatible | Pierde control granular de `cache_control` (Anthropic), `cachedContents` (Gemini), bloques `Thinking` firmados y extracción nativa de cuotas por familia. |
| Alt. C: Crates SDK de terceros por cada proveedor | Multiplica dependencias transitivas y clientes HTTP/TLS duplicados, amenazando `OPT-001` (`< 5 MB`) y `OPT-003` (`< 20 MB`), e impide garantizar orden JSON uniforme. |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: Al reutilizar `hyper` + `rustls` sin SDKs externos ni parsers AST pesados, el impacto de `brisa-llm` en el binario release y RSS se mantiene acotado dentro de los presupuestos de `ADR-001` (pendiente de verificación empírica en PoC tras instalar `rustup`).
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: La estabilidad byte-a-byte del prefijo maximiza *cache hits*, mientras que el núcleo mínimo de 5 tools, *Read Ledger*, *outlines* y plegado reducen tokens enviados por turno y evitan relecturas redundantes.
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: El aislamiento de API keys evita su herencia a subprocesos y A2A; `/handoff` y telemetría (`usage-YYYY-MM.jsonl`) aplican redacción determinista `DP-013` antes de persistir o cambiar de proveedor.
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: Cada adaptador está aislado detrás de `trait LlmProvider` y validado con pruebas unitarias sobre servidores mock SSE deterministas, facilitando añadir proveedores o perfiles sin tocar `brisa-core` ni `brisa-tui`.

## 5. Plan de Reversión o Evolución

- **Si un proveedor introduce cambios de esquema o nuevo modo de streaming**: Actualizar únicamente su módulo adaptador en `brisa-llm` manteniendo intacto el modelo canónico y los tests de contrato SSE.
- **Si un endpoint OpenAI-compatible requiere extensiones particulares**: Añadir un perfil declarativo en la configuración de `OpenAiCompatible` sin crear un quinto adaptador nativo.
- **Si las pruebas empíricas de `OPT-001` muestran exceso de tamaño por tablas de precios/modelos**: Externalizar catálogos extensos de modelos a archivo de configuración/datos local manteniendo solo los perfiles base embebidos.
