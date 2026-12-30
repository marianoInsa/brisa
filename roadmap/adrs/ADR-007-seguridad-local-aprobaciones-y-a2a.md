# ADR-007: Modelo de Seguridad Integral, Aislamiento de Secretos y Protección A2A

| Campo | Valor |
|---|---|
| **ID** | `ADR-007` |
| **Fecha** | `2026-12-29` |
| **Estado** | `Aprobado` |
| **Spike origen** | `SPIKE-06` (`KB-006`) |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Brisa ejecuta herramientas shell, lee/edita repositorios potencialmente no confiables, persiste sesiones locales, aprende habilidades reutilizables y se comunica con agentes A2A locales y remotos. Esto exige defensa en profundidad sin fricción operativa ni fugas de credenciales.

La decisión responde a `RNF-006`, `RNF-007`, `RNF-008`, `RNF-010`, `RNF-015`, `OPT-015` y a las decisiones cerradas `DP-001`, `DP-007` y `DP-013`.

## 2. Decisión Tomada

1. **Modos de aprobación y parser shell dual (`DP-007`, `RNF-007`)**: Soportar perfiles `read`, `ask`, `auto` (default) y `yolo` (exclusivo vía `--yolo` con banner permanente). En `auto`, aplicar una matriz de riesgo determinista respaldada por un parser de tokens/AST shell propio para POSIX (`sh`/`bash`) y Windows (`PowerShell`/`cmd`) que exige confirmación humana en comandos destructivos, pipes a intérprete, ejecución indirecta/ofuscada (`PowerShell -EncodedCommand`/`iex`/backticks/aliases, `cmd` `^`/`%VAR%`, POSIX `eval`/`xargs`/`find -exec`/`env`/`$IFS`), sustitución dinámica, red saliente y rutas sensibles o externas al workspace.
2. **Defensa de secretos en 4 capas (`DP-013`, `RNF-008`)**:
   - *Aislamiento*: API keys y tokens encapsulados en memoria; `env_clear()` + allowlist mínima en todo subproceso y cero propagación a pares A2A.
   - *Redactor determinista*: coincidencia exacta + patrones compilados + entropía acotada por contexto, reemplazando por `[REDACTED:<tipo>:<hash4>]` mediante **HMAC-SHA256 truncado con clave secreta local por instalación** (`<brisa_data_dir>/redact.key`).
   - *Permisos en disco*: `0700`/`0600` en Linux y DACL NTFS exclusiva del usuario en Windows para `<brisa_data_dir>` y artefactos sensibles, con verificación al arranque.
   - *Barrera en aprendizaje*: `brisa-learn` solo procesa trazas redactadas y excluye rutas/archivos sensibles.
3. **Etiquetas anti-*prompt-injection* y saneado (`OPT-015`)**: Delimitar contenido no confiable mediante etiquetas internas con nonce aleatorio por sesión (`<brisa_ctx_<nonce_hex>>`), combinadas con saneado estricto UTF-8 y neutralización de secuencias ANSI peligrosas y caracteres bidireccionales Unicode (*Trojan Source*).
4. **Seguridad A2A (`RNF-015`)**: Autenticación obligatoria en tiempo constante en todo servidor A2A; protección anti-SSRF/anti-rebinding en **cada** resolución de Agent Card, cada salto de redirección (`<= 2`) y **toda URL de `supportedInterfaces`** antes de `message/send`, `message/stream` o `tasks/*` (solo `https://`, validación DNS post-resolución contra loopback/RFC1918/link-local/CGNAT/ULA/mapped-IPv6 y conexión directa a la IP validada conservando SNI/hostname TLS); límites duros en payloads JSON-RPC (`<= 1 MB`) y streams SSE (tope por evento, cuota acumulada, timeout de inactividad y duración máxima de tarea para proteger `OPT-003`); y prevención de bucles mediante `max_depth <= 4` monotónico, tokens firmados en `call_chain` y límite global de tareas concurrentes.

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. B: Lista negra simple de subcadenas en shell sin parser ni redacción HMAC | Vulnerable a evasión trivial por quoting/pipes/encadenamiento y a ataques de diccionario sobre hashes simples de secretos. |
| Alt. C: Heredar entorno por defecto o permitir HTTP/IPs privadas en descubrimiento A2A | Viola `RNF-008` y `RNF-015`, exponiendo API keys a subprocesos y habilitando SSRF/DNS rebinding. |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: El parser de tokens shell, el redactor HMAC-SHA256 (reutilizando `sha2` de `ADR-004`) y el validador anti-SSRF operan en memoria con sobrecarga mínima estimada (< 100 KB en binario) y sin procesos auxiliares en reposo.
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: La validación determinista de riesgo y el saneado local ocurren en microsegundos sin consumir turnos del modelo ni invalidar prefijos cacheados (`OPT-005`).
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: Cubre `CA-012` mediante aislamiento estricto de credenciales, redacción correlacionable sin fuga, bloqueo anti-SSRF/anti-rebinding y prevención de bucles multi-agente.
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: Reglas declarativas, pruebas unitarias negativas deterministas y auditoría obligatoria por `security-privacy-auditor` antes de cerrar tarjetas de seguridad.

## 5. Plan de Reversión o Evolución

- **Si un caso de shell legítimo genera falsos positivos en `auto`**: Refinar las reglas del tokenizador/AST en `brisa-core::security` con cobertura de pruebas de regresión antes de relajar cualquier restricción.
- **Si en el futuro se habilitan webhooks push A2A (`Fase 6`)**: Aplicar exactamente el mismo validador anti-SSRF/anti-rebinding y verificación HMAC de firmas sobre los endpoints callback registrados.
