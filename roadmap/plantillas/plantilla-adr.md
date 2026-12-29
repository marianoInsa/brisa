# ADR-XXX: `<Título de la Decisión Arquitectónica>`

| Campo | Valor |
|---|---|
| **ID** | `ADR-XXX` |
| **Fecha** | `AAAA-MM-DD` |
| **Estado** | `Propuesto` \| `Aprobado` \| `Reemplazado por ADR-YYY` |
| **Spike origen** | `SPIKE-XX` (`KB-XXX`) |
| **Aprobado por** | `<Propietario / Desarrollador>` |

---

## 1. Contexto y Requisitos

Describir el problema técnico/operativo, las restricciones del entorno en terminal y los requisitos de [docs/REQUISITOS_Y_PRESUPUESTOS.md](../../docs/REQUISITOS_Y_PRESUPUESTOS.md) (`RF-*`, `RNF-*`, `OPT-*`, `DP-*`) que motivan esta decisión.

## 2. Decisión Tomada

Declaración clara y directa de la arquitectura, crate, protocolo o política elegida.

## 3. Alternativas Descartadas

| Alternativa | Motivo principal de descarte |
|---|---|
| `<Alternativa 1>` | `<Ej.: Incrementa el binario release por encima de 5 MB>` |
| `<Alternativa 2>` | `<Ej.: Introduce polling o complejidad operativa excesiva>` |

## 4. Consecuencias

- **Huella binaria, arranque, RSS e idle CPU (`OPT-001..004`)**: `<Impacto medido o proyectado>`
- **Eficiencia de tokens y latencia (`OPT-005..012`, `OPT-017`)**: `<Impacto en caché, turnos y contexto>`
- **Seguridad, privacidad y protocolo A2A (`RNF-006..010`, `RNF-015`)**: `<Controles obligatorios y pruebas asociadas>`
- **Mantenibilidad en Rust para 1 dev + agentes (`RNF-013`, `RNF-014`)**: `<Modularidad, pruebas y convenciones>`

## 5. Plan de Reversión o Evolución

¿Bajo qué condiciones se revisaría esta decisión y cuál sería la ruta de migración si cambia un supuesto?
