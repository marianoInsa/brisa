# ADR-005: Motor de Aprendizaje Proactivo Híbrido, Formato `SKILL.md` y Ciclo de Vida de Habilidades

| Campo | Valor |
|---|---|
| **ID** | `ADR-005` |
| **Fecha** | `2026-12-29` |
| **Estado** | `Aprobado` |
| **Spike origen** | `SPIKE-05` (`KB-005`) |
| **Aprobado por** | `Propietario (HITL)` |

---

## 1. Contexto y Requisitos

Brisa necesita detectar patrones recurrentes de confusión del agente seguida de corrección humana tanto de forma retrospectiva como en vivo, proponer habilidades reutilizables con evidencia trazable sin caer en sobreaprendizaje, y medir su efectividad tras la aprobación explícita del usuario. Todo ello debe operar sin consumir tokens en el monitoreo continuo, sin crear carpetas internas `.brisa/` en los repositorios del usuario y preservando el *prompt caching*.

Esta decisión responde a `RF-009`..`RF-015`, `RF-021`, `RF-022`, `RNF-002`, `RNF-003`, `RNF-006`, las optimizaciones `OPT-005` y `OPT-016`, y las decisiones cerradas `DP-004`, `DP-005`, `DP-006`, `DP-011`, `DP-013` y `DP-014`.

## 2. Decisión Tomada

1. **Pipeline híbrido en 3 etapas en `brisa-learn` (`DP-011`)**:
   - **Extractor determinista (0 tokens)**: analiza historial JSONL (`DP-002`) y eventos en vivo del bus (`OPT-010`) para capturar señales de fricción (*steering*, pausas con ajuste, rechazos de aprobación, errores repetidos seguidos de corrección y correcciones explícitas de alta señal).
   - **Agrupador local de firmas (0 tokens)**: normaliza señales en firmas canónicas en `<brisa_data_dir>/projects/<repo-hash>/learn-state.json` y aplica el doble umbral duro `DP-004` en ventana móvil de 30 días (`>= 2` sesiones distintas Y `>= 3` señales consistentes, o `>= 2` correcciones explícitas de alta señal en sesiones distintas), además de `/skill capture` manual y cooldown de 30 días al descartar.
   - **Síntesis bajo demanda (`< 2k` tokens o modo offline)**: invoca al modelo rápido configurado vía `brisa-llm` únicamente al cruzar `DP-004` (y en `/skill capture`) re-ejecutando el redactor `DP-013` justo antes de armar el payload `< 2k` tokens y encapsulando extractos como datos no confiables con delimitadores de sesión (`OPT-015`), con respaldo de plantilla determinista 0-token en modo offline.
2. **Formato `SKILL.md` abierto y carga progresiva determinista (`DP-006`, `DP-014`, `OPT-005`)**:
   - Adoptar `SKILL.md` (frontmatter YAML-subset parseado sin dependencias pesadas, tope `<= 64 KB` y saneado de escapes ANSI/Unicode bidi + `metadata.brisa` + sección `## Regla`) con ubicación por defecto en `.agents/skills/<id>/SKILL.md`, promoción fácil a global (`~/.agents/skills/<id>/SKILL.md`) y opción `repo-private` en `<brisa_data_dir>/projects/<repo-hash>/skills/`. Cero `.brisa/` en repositorios.
   - ***Pinning* criptográfico de `.agents/skills/`**: exigir aprobación inicial con **pinning de hash SHA-256** por archivo/árbol en `<brisa_data_dir>/trusted-repos.json` (`0600`/DACL NTFS); cualquier cambio posterior (`git pull`, cambio de rama, edición) invalida la confianza y re-exige aprobación mostrando el diff. Prohibido que skills de proyecto anulen políticas de seguridad globales o el modo de aprobación (`DP-007`). Respeto estricto a skills externas sin `metadata.brisa`.
   - Inyección progresiva solo de `## Regla` relevante ordenada deterministamente por `id` para preservar *prompt caching* (`OPT-005`), con visibilidad activa en sesión (`RF-015`).
3. **Motor anti-conflictos, obsolescencia y telemetría (`DP-005`, `RF-021`, `RF-022`)**:
   - Chequeo pre-aprobación de solapamiento de `triggers` y contradicciones con resolución humana obligatoria; precedencia `repo-private > proyecto > global` (acotada sin invalidar políticas globales de seguridad).
   - Estado de aprendizaje (`learn-state.json`), métricas mutables (`skills-metrics.json`) y `repo-private` persistidos en `<brisa_data_dir>/projects/<repo-hash>/` con permisos `0700`/`0600` (DACL NTFS) y escritura atómica (`file_lock + write-temp + fsync + rename`), exponiendo bandera `needs_review` (`20` sesiones sin uso, `60` días inactiva o re-corrección alta) sin borrado silencioso y `LearnMetricsSnapshot` al Panel Autónomo.

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| Alt. B: Evaluador LLM continuo al final de cada turno/sesión | Consumo continuo de tokens, mayor latencia, alta propensión al sobreaprendizaje (`RNF-002`) y ruido de propuestas. |
| Alt. C: Sistema puramente basado en reglas/plantillas sin síntesis LLM | Genera borradores literales rígidos y poco generalizables frente a variaciones del problema, degradando la UX (`RF-012`). |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: Al prescindir de motores NLP/ML locales y de crates YAML completos, `brisa-learn` mantiene impacto mínimo en binario y RSS; la suscripción por eventos (`OPT-010`) preserva `0%` CPU en reposo (pendiente de medición empírica tras instalar `rustup`).
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: Cero gasto de tokens en detección y agrupación; síntesis acotada `< 2k` tokens solo tras recurrencia confirmada; carga progresiva ordenada por `id` mantiene intacto el prefijo de *prompt caching*.
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: Exclusión de archivos sensibles y redacción determinista `DP-013` antes de persistir estado o invocar síntesis LLM; confirmación única de confianza al abrir `.agents/skills/` mitiga *prompt injection*; cero datos fuera de `<brisa_data_dir>` sin consentimiento.
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: Separación clara en `extractor`, `grouper`, `synthesizer`, `skill_store` y `conflict_lifecycle`, 100% verificable de forma determinista con trazas JSONL sintéticas.

## 5. Plan de Reversión o Evolución

- **Si los falsos positivos o duplicados semánticos superan lo esperado en producción**: Ajustar la similitud léxica/normalización de `SignatureKey` o elevar los umbrales de `DP-004` sin alterar el formato `SKILL.md` ni el resto del pipeline.
- **Si en el futuro se requiere deshabilitar toda síntesis externa por política corporativa**: Activar por defecto `learn.offline_only = true` manteniendo intactos extractor, agrupador, gestor `SKILL.md` y métricas locales.
- **Si el ecosistema estándar de Agent Skills incorpora nuevos campos obligatorios en frontmatter**: Extender el parser YAML-subset manteniendo retrocompatibilidad con `metadata.brisa.schema = 1`.

## 6. Adenda de Escalamiento Determinístico y Verificación (`ADR-010`, 2026-12-30)

1. **`RatchetEscalator` de 3 niveles**: Al cruzar el umbral `DP-004` o al cerrar un fallo recurrente en `En Verificación`, `brisa-learn` prioriza la prevención en orden estricto (siempre con aprobación humana explícita `RF-013`, sin activación silenciosa):
   - **Nivel 1 (`CleanupOrderProposal`)**: detección nativa (`OPT-009`) de ocurrencias restantes del mismo anti-patrón en el código base para generar una orden de limpieza acotada.
   - **Nivel 2 (`DeterministicRuleProposal`)**: borrador de regla estática (*linter*, *hook* o test de contrato invariante) ejecutable con `0` tokens por turno.
   - **Nivel 3 (`SkillDraftProposal`)**: síntesis de `SKILL.md` compacto únicamente para lecciones no mecanizables.
2. **Ciclo completo de memoria (3 operaciones) e higiene de comentarios**: Además de `reflect` (captura post-sesión) y `ruminate` (minado retrospectivo), incorpora `/meditate` para auditoría periódica de contradicciones entre memoria y habilidades activas, poda de notas obsoletas y promoción de principios implícitos, junto con preferencia por tipos/linters frente a comentarios narrativos redundantes.
3. **Habilidades de Verificación (`verify-*`)**: Extensión declarativa del parser `SKILL.md` (con *pinning* SHA-256 en `trusted-repos.json`) con **mapa de comportamiento particionado** en `references/features/*.md` (`README.md` + `multi-surface-journeys.md`), paso obligatorio `doctor` (frescura de build y aislamiento por *worktree*), *Proof Bar* (sin `sleep` fijos ni pruebas por `eval` interno; verificar efectos secundarios reales) y comando `/verify maintain` contra *drift*, ejecutándose siempre como subprocesos externos sin inflar el binario `brisa`.
