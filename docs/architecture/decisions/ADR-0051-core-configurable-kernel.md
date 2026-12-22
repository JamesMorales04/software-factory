---
id: ADR-0051
status: Accepted
date: 2026-12-22
owner: product-owner
supersedes: null
partial_supersession:
  - ADR-0026-device-sessions-and-local-owner-bootstrap.md
  - ADR-0028-device-pairing-approval-boundary.md
  - ADR-0029-request-scoped-operator-approval.md
  - ADR-0049-per-role-agents-and-operation-supervision.md
---
# ADR-0051: Core como kernel configurable, local-first y portable

**Status:** Accepted — 2026-12-22 por dirección explícita del Product Owner.
Implementación en curso; este ADR no declara verificado ningún wave.

**Supersede parcialmente:** la capa de enrollment/sesiones/cookies/CSRF/códigos
de recuperación de Office de ADR-0026, el pairing de ADR-0028 y la aprobación
manual de inicio de ADR-0029 para el producto local de un único Owner. ADR-0027
(Tailscale) permanece vigente como topología de acceso remoto privado.

**Extiende:** ADR-0006 (cambios rompientes tempranos), ADR-0033 (revisión
provider-agnóstica), ADR-0034 (telemetría sin topes de productividad), ADR-0035
(TRUSTED_LOCAL), ADR-0037/ADR-0038 (autonomía), ADR-0039/ADR-0041 (planificación
y entorno agnóstico), ADR-0044 (tool gateway), ADR-0050 (tool acquisition).

**Contrato de configuración:** [local-config](../../contracts/local-config.md).

## Contexto y problema

El producto es usado por un único Owner en local con acceso remoto privado por
Tailscale. Sin embargo, Core contiene supuestos y acoplamientos que limitan su
funcionamiento como fábrica agnóstica de software:

- proveedores/modelos/rutas y funding hardcodeados (`opencode-go`,
  `deepseek-v4.1-flash`, `gpt-6-luna`, `SUPPORTED_ROUTES`, lista cerrada de
  adapters y `provider_settings.kind CHECK`);
- taxonomías cerradas (`Capability`, `QualityProfile`, `CheckKind`,
  `ExecutionRole`) que impiden proyectos con capabilities, calidad o checks
  propios;
- topes de productividad arbitrarios (`MAX_WORK_UNITS` 8/24,
  `MAX_GRAPH_TASKS`, `MAX_CHECK_TIMEOUT_SECS=600`, `AGENTIC_PLAN_MAX_ATTEMPTS=3`)
  que cortan trabajo legítimo;
- metodología impuesta globalmente (`AGENTS.md`, ADRs, OpenSpec, estructura de
  documentación fija);
- adquisición de dependencias y conocimiento limitadas a Cargo/package.json;
- `x86_64-linux` fijo como única plataforma de entorno;
- una capa de enrollamiento/sesiones/cookies/códigos de recuperación innecesaria
  para un producto local de un solo Owner;
- una `EnvironmentSpec` inmutable que obliga a pausar/reiniciar cuando el
  agente necesita instalar una herramienta;
- ningún archivo portable que restaure toda la configuración y secretos tras
  cambiar de PC o borrar volúmenes;
- la revisión de consistencia del plan no tiene un lugar claro sin crear un
  agente nuevo innecesario.

## Decisiones

### 1. Core determinista, modelos no soberanos

Core es un **policy kernel + ledger + state machine**: autentica procesos
internos, aplica contratos, autoridad, paths/exclusiones, budgets opcionales,
leases/generations, hashes/digests, receipts y Gate. No juzga relevancia
semántica, calidad de plan ni corrección de código. Cada decisión se clasifica
`DETERMINISTIC`, `MODEL` o `HYBRID`; la salida de cualquier modelo es input no
confiable y nunca concede autoridad, scope, tools, budgets ni aceptación.

Se conserva la revisión semántica siempre activa y el `oracleDigest` existente.
El refactor de roles/agentes (Oracle independiente, roles, skills, reviewer
fleet) queda fuera de este programa y se rasa en
`docs/implementation/core-program-tracker.md`.

### 2. Sin compatibilidad legacy

No existe obligación de compatibilidad con modos, versiones de perfil, APIs o
schemas anteriores. Los cambios rompen interfaces internas y se actualizan
callers/tests/docs/fixtures en el mismo PR; no se añaden shims, dual-read,
`V1/V2` decoders, aliases ni modos antiguos. El archivo de configuración
portable sólo acepta el `schemaVersion` actual y rechaza versiones anteriores
sin conversión. Las migraciones de desarrollo pueden ser destructivas/limpias;
no se preservan datos previos no exportados.

### 3. Registries y configuración por proyecto/perfil

Providers/adapters, rutas de roles, capabilities, quality profile, check
kinds/tags, license policy, documentación, workflow/lane, plataforma,
dependencias, tools/MCP y límites explícitos se modelan como datos/configuración
validada. Presets opcionales (p. ej. `Generic`, `NodeBasic`) pueden existir en
el registry, pero la lógica de negocio no contiene nombres de proveedor,
modelo, stack o ecosistema ni enums cerrados que impidan valores nuevos.

El scope de paths es **allow-all menos exclusiones del proyecto**; no se exige
al Owner rellenar capabilities técnicas ni elegir un perfil de calidad cerrado.
Las capabilities se derivan o configuran como tokens.

### 4. Sin límites de productividad

Core no aplica topes de productividad: ni máximo de unidades de trabajo,
tareas de grafo, predecesores, intentos, replans, paths por unidad, tiempo total
de tarea ni timeout fijo de verificación. Los límites técnicos de seguridad
(tamaño de body, paginación, límites del contenedor/sandbox, watchdog de
proceso) son altos y configurables y no miden productividad.

Los budgets del charter (`maxCostMicros`, `maxWallClockSecs`, `maxRepairCycles`,
`maxToolInstalls`) son opcionales: `null` significa sin límite y se muestra
explícitamente en Office. Si el Owner los configura, se aplican de forma visible
y producen excepción/aviso según la política.

La detección de bucles se basa en **falta de delta de evidencia**: fingerprint
repetido de diff/workspace/fallos/estado sin progreso durante N ciclos, nunca en
reloj. Es configurable y desactivable por proyecto. Un build o test largo con
actividad/heartbeat no se corta. El no-progress puede diagnosticar, preguntar o
pausar según configuración; la cancelación explícita del Owner siempre existe.

### 5. Acceso local directo y Tailscale privado

Para un único Owner local se elimina de producto la capa de enrollment de
dispositivo, pairing, sesiones/cookies de Office, CSRF de usuario y códigos de
bootstrap/recovery. Office abre directo contra Core en loopback. Los procesos
internos usan tokens de servicio gestionados automáticamente por el stack/config
(no visibles para el Owner).

ADR-0027 y `compose.tailscale.yaml` permanecen como topología de acceso remoto
privado: Tailscale Serve por Unix socket aislado, origen HTTPS exacto, sin
Funnel, sin exponer Core/Worker/Supervisor por la interfaz Tailscale. La
pertenencia a la tailnet privada del Owner es la frontera de acceso remoto; no
se exige login/enrollment de Factory para usar Office por Tailscale. La
configuración Tailscale (habilitado, hostname, origen confiable, auth key
opcional) forma parte del archivo portable. Si en el futuro se requiere un
token estático opcional para acceso remoto, será configuración adicional y no
un prerrequisito.

### 6. Configuración portable sin master key

Existe un archivo local `factory.local.json` ignorado por Git con **toda** la
configuración y secretos necesarios para reconstruir la aplicación tras borrar
volúmenes o cambiar de PC: runtime, acceso/Tailscale, providers y tokens,
perfiles/roles, proyectos/charters/exclusiones/calidad/licencias/plataforma,
tools/MCP, GitHub y políticas. Se versiona `factory.example.json` con todos los
campos y placeholders. No se mantiene master key ni cifrado en reposo para este
producto local: el archivo es la fuente local de secretos y el import los
incorpora; permisos locales recomendados `0600`. La configuración runtime vive
en el JSON y admite override por variables de entorno con precedencia
documentada (`env > config > defaults`).

El import es atómico, valida todo el archivo, rechaza trabajo activo o exige
volumen nuevo, y no restaura estado de trabajo (Campaigns, workspaces,
candidates, receipts, audit, sesiones). Si más adelante se quiere preservar
trabajo en curso, será un backup/checkpoint de estado separado.

### 7. Entorno mutable con revisiones inmutables

`EnvironmentSpec` deja de ser una barrera inmutable que impide instalar
herramientas. El estado activo es un `EnvironmentHead` mutable por proyecto o
intento con `dynamicTools.autoInstall` habilitado por defecto; cada instalación
correcta crea una `EnvironmentRevision` inmutable y activa atómicamente la nueva
revisión. `install_tool` se resuelve automáticamente dentro de la política de
licencias/local-reversible (y budget opcional), sin pausar ni reiniciar el
attempt. Los checks ejecutados en una revisión anterior quedan stale y se
re-ejecutan automáticamente; el Gate exige que los checks requeridos hayan
pasado en la revisión final. Un fallo de build/instalación conserva la revisión
anterior; rollback explícito disponible. La evidencia final guarda el digest de
la revisión usada.

### 8. Planner existente, no PlanCritic

La revisión de consistencia objetivo↔`PlanSummary` usa el rol `planner` ya
existente y sus hallazgos son estructurados y no soberanos. No se añade un
agente `PlanCritic`. No se crea un rol Oracle independiente en este programa;
queda anotado en el tracker de roles/agentes.

### 9. Operación y alcance

- Los resultados grandes/lógicos se paginan; logs grandes son artefactos, no
  filas; retención y tamaños de payload son técnicos y configurables.
- Windows real (launcher, WSL2/Podman Machine, path policy) es un frente
  separado rastreado en el tracker; configurar el target Nix no equivale a
  soporte Windows host.
- Evals/trazas y medición de accepted delivery se incorporan a la aceptación
  funcional; no se asume que más scaffolding mejore resultados.

## Consecuencias

- Se eliminan numerosos enums/constantes/branches y se reemplazan por registries,
  schemas y configuración; el esquema de config se convierte en contrato de
  primera clase.
- Los agentes pueden trabajar en proyectos de cualquier stack, pedir
  herramientas y continuar sin bloqueos artificiales.
- El costo de un `factory.local.json` con secretos en claro se acepta para uso
  local single-owner; la mitigación es `.gitignore`, permisos y no exponerlo.
- Al no haber legacy, cada ola puede borrar código y tests obsoletos sin
  mantener caminos antiguos.
- El refactor de roles/agentes y el soporte Windows real siguen siendo trabajos
  posteriores rastreados, no bloqueantes para este programa Core-first.

## Alternativas rechazadas

- Mantener auth/enrollment multi-dispositivo para un solo Owner local: fricción
  sin valor de producto.
- Mantener `EnvironmentSpec` completamente inmutable: obliga a pausar/reiniciar
  por cada herramienta; se prefiere head mutable + revisiones auditables.
- Añadir `PlanCritic` como agente nuevo: duplica Planner; se reutiliza Planner.
- Topes fijos de intentos/tiempo: contradicen ADR-0034 y cortan trabajo largo
  legítimo; se reemplazan por no-progress de evidencia y budgets opcionales.
- Cifrado en reposo/master key para el archivo portable local: complejidad sin
  beneficio para el caso de uso actual; se difiere si hay acceso remoto
  multiusuario real.
