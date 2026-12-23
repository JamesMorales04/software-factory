import type { Catalog } from "./catalog.en";

export const es: Catalog = {
  "common.retry": "Reintentar",
  "status.accepted": "Aceptado",
  "status.active": "Activo",
  "status.ambiguous": "Ambiguo",
  "status.authorized": "Autorizado",
  "status.blocked": "Bloqueado",
  "status.blockedAuthorization": "Requiere autorización",
  "status.cancelRequested": "Cancelación solicitada",
  "status.cancelled": "Cancelado",
  "status.candidateReady": "Candidato listo",
  "status.changesRequested": "Cambios solicitados",
  "status.current": "Actual",
  "status.pass": "Aprobado",
  "status.cleaned": "Limpiado",
  "status.completed": "Completado",
  "status.created": "Creado",
  "status.deferred": "Diferido",
  "status.disabled": "Deshabilitado",
  "status.dispatched": "Despachado",
  "status.enabled": "Habilitado",
  "status.expired": "Caducado",
  "status.fenced": "Aislado",
  "status.idle": "Inactivo",
  "status.ownerRequired": "Owner requerido",
  "status.released": "Liberado",
  "status.starting": "Iniciando",
  "status.validated": "Validado",
  "status.applied": "Aplicado",
  "status.rejected": "Rechazado",
  "status.failed": "Fallido",
  "status.healthy": "Saludable",
  "status.humanRequired": "Requiere intervención",
  "status.intent": "Iniciando",
  "status.leased": "Concedido",
  "status.notTested": "No probado",
  "status.orphaned": "Huérfano",
  "status.pending": "Pendiente",
  "status.queued": "En cola",
  "status.repairRequired": "Requiere reparación",
  "status.reserved": "Reservado",
  "status.running": "En ejecución",
  "status.settled": "Liquidado",
  "status.stale": "Desactualizado",
  "status.unknown": "Desconocido",
  "status.unmeasured": "Sin medición",
  "status.unhealthy": "No saludable",
  "common.errorTitle": "Algo salió mal",
  "common.unknown": "Desconocido",
  "common.notRecorded": "sin registrar",
  "common.notSet": "sin definir",
  "common.dash": "—",
  "common.actions": "Acciones",

  "nav.group.workspace": "Espacio de trabajo",
  "nav.director": "Director",
  "nav.newRequest": "Nueva solicitud",
  "nav.home": "Inicio",
  "nav.decisionInbox": "Bandeja de decisiones",
  "nav.decisions": "Decisiones",
  "nav.projects": "Proyectos",
  "nav.campaigns": "Campañas",
  "nav.requests": "Solicitudes",
  "nav.issues": "Incidencias",
  "nav.agents": "Agentes",
  "nav.agentOffice": "Oficina de agentes",
  "nav.runtime": "Actividad y telemetría",
  "nav.settings": "Configuración",
  "nav.accessDevices": "Acceso y dispositivos",
  "nav.request": "Solicitud",
  "nav.projectFiles": "Archivos del proyecto",
  "nav.projectDetail": "Detalle del proyecto",
  "nav.campaignDetail": "Detalle de la campaña",
  "nav.agentParticipant": "Participante de la oficina de agentes",
  "nav.factoryOffice": "Factory Office",

  "shell.openSettings": "Abrir configuración",
  "shell.owner": "Propietario",
  "shell.ownerSession": "Sesión local del propietario",
  "workspace.context": "Contexto del espacio de trabajo",
  "workspace.project": "Proyecto",
  "workspace.quality": "Perfil de calidad",
  "workspace.projectAria": "Proyecto del espacio de trabajo",
  "workspace.qualityAria": "Perfil de calidad del espacio de trabajo",
  "workspace.selectProject": "Selecciona un proyecto",
  "workspace.selectProfile": "Selecciona un perfil de ejecución",
  "workspace.default": "predeterminado",
  "workspace.loading": "Cargando…",
  "workspace.unavailable": "No disponible",
  "shell.skipToMain": "Saltar al contenido principal",
  "shell.preferences": "Preferencias de visualización",
  "shell.primaryNavigation": "Navegación principal",
  "shell.navigation": "Principal",
  "shell.closeDrawer": "Cerrar el panel de navegación",
  "shell.closeNavigation": "Cerrar la navegación",
  "shell.expandNavigation": "Expandir la navegación",
  "shell.collapseNavigation": "Contraer la navegación",
  "shell.toggleNavigation": "Mostrar u ocultar la navegación",
  "shell.commandTriggerAria":
    "{search} {shortcut}: abrir la navegación por comandos",
  "shell.search": "Buscar",
  "shell.mainHeading": "Centro de mando de Factory Office",
  "shell.unknownRoute": "Ruta desconocida.",
  "shell.language.label": "Idioma de visualización",
  "shell.theme.system": "Tema del sistema",
  "shell.theme.light": "Tema claro",
  "shell.theme.dark": "Tema oscuro",
  "shell.theme.switch": "{theme} — cambiar",
  "shell.theme.switchAria": "{theme}; cambiar de tema",
  "shell.density.comfortable": "cómoda",
  "shell.density.compact": "compacta",
  "shell.density.switch": "Densidad {density} — cambiar",
  "shell.density.switchAria": "Densidad {density}; cambiar de densidad",
  "shell.lock": "Bloquear Office",
  "shell.health.healthy": "Core disponible",
  "shell.health.unreachable": "Core inaccesible",
  "shell.health.checking": "Comprobando Core",
  "shell.command.title": "Navegación por comandos",
  "shell.command.description":
    "Busca páginas de Office implementadas y abre una.",
  "shell.command.placeholder": "Buscar páginas implementadas…",
  "shell.command.searchLabel": "Buscar páginas implementadas",
  "shell.command.pages": "Páginas",
  "shell.command.empty": "Ninguna página implementada coincide.",
  "shell.command.hint":
    "Solo navegación. Las acciones de Office permanecen en su página autenticada.",

  "app.connecting": "Contactando con Factory Core…",
  "app.coreUnavailable": "Factory Core no está disponible.",
  "app.setup.title": "Configura esta Factory",
  "app.recover.title": "Recuperar el acceso local",
  "app.setup.description":
    "Ejecuta ./factory open en esta estación de trabajo. Introduce la confirmación única del propietario que proporciona. Se envía una sola vez por esta conexión local y nunca se coloca en la URL de la página.",
  "app.recover.description":
    "Introduce la confirmación única del propietario que proporciona ./factory recover. Este navegador no puede recuperar la propiedad por sí solo.",
  "app.recover.unavailable":
    "Este navegador no tiene una sesión de dispositivo activa. Ejecuta ./factory recover en la estación de trabajo para emitir una nueva confirmación única y vuelve a cargar esta página.",
  "app.ownerCode.label": "Confirmación única del propietario",
  "app.ownerCode.placeholder": "Código de confirmación",
  "app.deviceName.label": "Nombre de este dispositivo",
  "app.deviceName.placeholder": "Mi estación de trabajo",
  "app.enroll": "Inscribir este dispositivo",
  "app.enrolling": "Creando una sesión segura…",
  "app.enroll.error": "No se pudo inscribir al propietario.",
  "app.lock.error": "No se pudo finalizar esta sesión de dispositivo.",

  "home.title": "Inicio",
  "home.projects.error": "No se pudieron cargar los Proyectos desde Core.",
  "home.projects.retry": "Reintentar Proyectos",
  "home.lead.kicker": "Conversación con tu Lead",
  "home.composer.title": "¿Qué quieres construir hoy?",
  "home.composer.description":
    "Cuéntale al Lead el resultado que quieres. Apruebas el plan antes de que empiece el trabajo.",
  "home.composer.autopilotTitle": "¿Qué debe construir la Factory?",
  "home.composer.autopilotDescription":
    "Describe el resultado. El Lead evalúa, congela e inicia trabajo R0 bajo la política autónoma que habilitaste.",
  "home.projects.loading": "Cargando Proyectos…",
  "home.projects.emptyTitle": "Registra primero un Proyecto",
  "home.projects.emptyDescription":
    "Una solicitud está vinculada a un Proyecto activo de Core. El registro congela un commit base y no concede autoridad de ejecución.",
  "home.projects.open": "Abrir Proyectos",
  "home.projectFallback": "Proyecto {id}",
  "home.project.label": "Proyecto",
  "home.project.select": "Selecciona un Proyecto",
  "home.objective.label": "Tu instrucción al Lead",
  "home.objective.placeholder":
    "Describe qué quieres construir, corregir o mejorar…",
  "home.profile.label": "Perfil de ejecución",
  "home.autopilot.unsupported":
    "Este perfil declara inicio automático R0, pero la ejecución autónoma requiere actualmente rutas de suscripción OpenCode Go para el Lead y el implementador. El envío usará revisión manual del plan.",
  "home.autopilot.hint":
    "Este perfil ejecuta solicitudes R0 automáticamente: el Lead evalúa, congela e inicia sin aprobación por solicitud.",
  "home.profile.routes": "Detalle de la política de ejecución",
  "home.profile.routesHint":
    "Las rutas de modelo vienen de Agentes → agents.routes. Los perfiles solo contienen política.",
  "home.profile.coreDefaultUnavailable":
    "Perfil predeterminado (lista no disponible)",
  "home.profile.loading": "Cargando perfiles…",
  "home.profile.coreDefault": "Perfil predeterminado",
  "home.profile.unavailableSuffix": " — no disponible",
  "home.profile.globalDefault": "Predeterminado global",
  "home.profile.projectDefault": "Predeterminado del Proyecto",
  "home.profiles.unavailable":
    "Los perfiles de ejecución no están disponibles en esta compilación de Core. Si envías sin un perfil explícito, Core resuelve su predeterminado del Proyecto o global; si no existe, Core rechaza la solicitud.",
  "home.profiles.retry": "Reintentar perfiles",
  "home.profiles.error": "No se pudieron cargar los perfiles de ejecución.",
  "home.profiles.empty":
    "No hay perfiles de ejecución configurados. Core resuelve un predeterminado cuando existe; de lo contrario, rechaza la solicitud.",
  "home.profile.warnings": "Core informa advertencias para {name}:",
  "home.profile.notExecutable":
    "Este perfil está declarado pero no es ejecutable. Elige un perfil ejecutable o el predeterminado de Core.",
  "home.profile.notExecutableError":
    "El perfil de ejecución seleccionado no es ejecutable en esta compilación de Core. Elige otro perfil.",
  "home.approval.title": "Aprobación explícita obligatoria.",
  "home.approval.body":
    "El Lead planifica; tú apruebas antes de que empiece el trabajo.",
  "home.approval.autopilotTitle": "Piloto automático R0 habilitado.",
  "home.approval.autopilotBody":
    "El Lead evalúa, congela e inicia dentro de tu política; puedes cancelar en cualquier momento.",
  "home.policy.title": "Habilitar ejecución gobernada",
  "home.policy.autopilotTitle": "Habilitar ejecución autónoma R0",
  "home.policy.description":
    "Core exige una política de ejecución explícita y acotada para este Proyecto y la revisión exacta del perfil antes de crear la solicitud de Lead. Esta concesión no es autónoma y se limita a trabajo R0; no habilita el inicio automático.",
  "home.policy.autopilotDescription":
    "Una política acotada autoriza al Lead a evaluar, congelar e iniciar trabajo R0 automáticamente para este Proyecto y la revisión exacta del perfil. También confirma que Extra Usage está DESACTIVADO. Puedes cancelar cualquier solicitud en todo momento.",
  "home.policy.profile": "Perfil",
  "home.policy.project": "Proyecto",
  "home.policy.revision": "Revisión {revision}",
  "home.policy.allowedPaths": "Rutas permitidas",
  "home.policy.capabilities": "Capacidades",
  "home.policy.implementerRoute": "Ruta del Implementador",
  "home.policy.objectiveScope": "Alcance del objetivo",
  "home.policy.none": "Ninguna",
  "home.policy.risk": "riesgo {classes}",
  "home.policy.autonomous": "inicio autónomo habilitado",
  "home.policy.nonAutonomous": "no autónomo; requiere aprobación explícita",
  "home.policy.grantLifetime": "Vigencia de la concesión",
  "home.policy.grantLifetimeValue":
    "Válida {days} días · {parallel} operación de implementación concurrente",
  "home.policy.technical":
    "Core también aplica tiempos máximos por operación, límites de solicitud y respuesta, límites de generación y supervisión determinista del progreso. Son límites técnicos de seguridad, no turnos, intentos, sesiones ni fechas límite de Campaña.",
  "home.policy.scopeMissing":
    "Core exigió una política de ejecución pero no devolvió el perfil y el alcance exactos del Proyecto. Actualiza la página e inténtalo de nuevo.",
  "home.policy.acknowledge":
    "Autorizo esta política de ejecución R0 no autónoma y acotada para la configuración exacta del Proyecto y la revisión del perfil mostradas.",
  "home.policy.acknowledgeAutopilot":
    "Autorizo la ejecución automática R0, confirmo que Extra Usage está DESACTIVADO y permito que el Lead evalúe, congele e inicie dentro de esta política.",
  "home.policy.dismiss": "Ahora no",
  "home.policy.error": "No se pudo habilitar la política de ejecución.",
  "home.policy.enable": "Habilitar ejecución gobernada",
  "home.policy.enableAutopilot": "Habilitar ejecución autónoma R0",
  "home.policy.enabling": "Habilitando ejecución gobernada…",
  "home.validation.project": "Selecciona un Proyecto.",
  "home.validation.objective":
    "Describe el resultado de ingeniería que quieres.",
  "home.request.error": "No se pudo enviar la solicitud.",
  "home.request.endpointUnavailable":
    "La entrada unificada de solicitudes no está disponible en esta compilación de Core. El cliente tipado de Office está listo, pero Core no expone /intake/requests.",
  "home.submit": "Enviar al Lead",
  "home.submitting": "Enviando…",
  "home.keyboardHint": "Ctrl/⌘ + Intro para enviar",
  "home.suggestions.label": "Sugerencias",
  "home.suggestions.issue": "Corregir una incidencia de GitHub",
  "home.suggestions.issueSeed": "Corrige la incidencia de GitHub: ",
  "home.suggestions.performance": "Mejorar el rendimiento",
  "home.suggestions.performanceSeed": "Mejora el rendimiento de ",
  "home.suggestions.integration": "Añadir una integración",
  "home.suggestions.integrationSeed": "Añade una integración para ",
  "home.suggestions.refactor": "Refactorizar un módulo",
  "home.suggestions.refactorSeed": "Refactoriza el módulo ",
  "home.suggestions.tests": "Añadir pruebas",
  "home.suggestions.testsSeed": "Añade pruebas para ",
  "home.recent.viewAll": "Ver todo",
  "home.recent.title": "Trabajo reciente",
  "home.recent.loading": "Cargando solicitudes…",
  "home.recent.unavailable":
    "El historial unificado de solicitudes no está disponible en esta compilación de Core. El compositor y las vistas operativas existentes siguen disponibles.",
  "home.recent.error": "No se pudieron cargar las solicitudes recientes.",
  "home.recent.retry": "Reintentar solicitudes",
  "home.recent.emptyTitle": "Aún no hay solicitudes",
  "home.recent.emptyDescription":
    "Envía la primera instrucción arriba. Su estado y conversación aparecerán aquí.",
  "home.thread.kicker": "Conversación",
  "home.thread.title": "Tu Lead",
  "home.thread.you": "Tú",
  "home.thread.lead": "Lead",
  "home.thread.next": "Siguiente: {action}",
  "home.thread.loading": "Cargando conversación…",
  "home.thread.error": "No se pudo cargar la vista previa de la conversación.",
  "home.thread.continue": "Continuar conversación",
  "home.thread.state.SUBMITTED":
    "Esperando a que el Lead evalúe esta solicitud.",
  "home.thread.state.ASSESSING": "El Lead está evaluando esta solicitud.",
  "home.thread.state.PLAN_READY": "El Lead ha preparado un plan para revisar.",
  "home.thread.state.AWAITING_APPROVAL":
    "El plan está listo para tu aprobación.",
  "home.thread.state.EXECUTING": "El Lead está coordinando el trabajo.",
  "home.thread.state.BLOCKED":
    "El trabajo está bloqueado y requiere tu atención.",
  "home.thread.state.FAILED": "El último paso falló.",
  "home.thread.state.COMPLETED": "Esta conversación ha terminado.",
  "home.thread.state.CANCELLED": "Esta conversación se canceló.",
  "home.side.aria": "Conversación, decisiones y estado de la Factory",
  "home.status.title": "Estado de la Factory",
  "home.status.healthy": "Correcto",
  "home.status.unhealthy": "Con problemas",
  "home.status.loading": "Comprobando el estado de la Factory…",
  "home.status.error": "No se pudo actualizar el estado de la Factory.",
  "home.status.unavailable":
    "El estado de la Factory no está disponible: {error}",
  "home.status.retry": "Reintentar estado",
  "home.status.refreshFailed":
    "Falló la última actualización: {error}. Se muestra la última instantánea autoritativa.",
  "home.status.retryNow": "Reintentar ahora",
  "home.status.workers": "Trabajadores",
  "home.status.activeAgents": "Agentes activos",
  "home.status.needsReview": "Requieren revisión: {count}",
  "home.status.updated": "Actualizado {date}",
  "home.status.openRuntime": "Abrir Entorno",
  "home.status.openOverview": "Abrir Resumen",
  "home.active.unavailable":
    "No disponible hasta que cargue el estado de Core.",
  "home.decisions.title": "Requiere tu atención",
  "home.decisions.open": "Abrir Decisiones",
  "home.decisions.noneTitle": "Nada requiere una decisión",
  "home.decisions.noneDescription":
    "Las aprobaciones, reparaciones de la Puerta y el uso sin resolver aparecen cuando Core los registra.",

  "request.state.SUBMITTED": "Enviada",
  "request.state.ASSESSING": "Evaluando",
  "request.state.PLAN_READY": "Plan listo",
  "request.state.AWAITING_APPROVAL": "Pendiente de aprobación",
  "request.state.EXECUTING": "En ejecución",
  "request.state.BLOCKED": "Bloqueada",
  "request.state.FAILED": "Fallida",
  "request.state.COMPLETED": "Completada",
  "request.state.CANCELLED": "Cancelada",
  "requests.title": "Solicitudes",
  "requests.description":
    "Todas las solicitudes y su estado actual, filtradas por Proyecto.",
  "requests.updated": "Actualizado {date}",
  "requests.new": "Nueva solicitud",
  "requests.loading": "Cargando solicitudes…",
  "requests.emptyTitle": "Ninguna solicitud coincide",
  "requests.emptyDescription":
    "Cambia el filtro de Proyecto o estado, o inicia una nueva solicitud.",
  "requests.start": "Iniciar una solicitud",
  "requests.unknownProject": "Proyecto no disponible",
  "requests.filter.project": "Proyecto",
  "requests.filter.allProjects": "Todos los Proyectos",
  "requests.filter.state": "Estado",
  "requests.filter.allStates": "Todos los estados",
  "requests.error.load": "No se pudieron cargar las solicitudes.",
  "request.mode.REVIEW_PLAN": "Revisar plan",
  "request.mode.AUTONOMOUS": "Autónoma",

  "request.workspace.description":
    "Solicitud del operador, evaluación derivada de Core y el plan exacto y el estado de autoridad que hay detrás de la ejecución.",
  "request.meta.request": "Solicitud",
  "request.meta.project": "Proyecto",
  "request.meta.profile": "Perfil",
  "request.meta.profileValue": "{name} r{revision}",
  "request.meta.updated": "Actualizada {date}",
  "request.openCampaign": "Abrir Campaña",
  "request.openCampaignWithId": "Abrir Campaña {id}",
  "request.backHome": "Volver a Inicio",
  "request.load.error": "No se pudo cargar la solicitud.",
  "request.notFound": "Solicitud no encontrada",
  "request.load.title": "No se pudo cargar la solicitud",
  "request.loading": "Cargando la solicitud…",
  "request.retryNow": "Reintentar ahora",
  "request.offline":
    "No se pudo actualizar Core: {error}. Se muestra la última respuesta cargada {loadedAt}. La solicitud se actualizó por última vez {updatedAt}. Las acciones están en pausa hasta la próxima actualización correcta.",
  "request.authorization.requiredTitle": "Autorización requerida.",
  "request.authorization.requiredBody":
    "Core mantiene el plan congelado. La ejecución solo comienza tras una aprobación explícita del operador; la aprobación no puede ampliar el plan, el presupuesto, la ruta ni las rutas permitidas.",
  "request.authorization.unavailableTitle": "Autorización no disponible.",
  "request.authorization.unavailableFallback":
    "Core no proporcionó un motivo para este estado.",
  "request.authorization.unavailableBody":
    "La solicitud no puede iniciarse hasta que Core pueda derivar la autorización.",
  "request.authorization.notRequired":
    "Core informa de que esta solicitud no requiere autorización adicional. El estado del ciclo de vida de la Campaña sigue siendo autoritativo.",
  "request.action.error": "No se pudo completar la operación de Core.",
  "request.fenced.withId":
    "Ya se inició una Campaña ({id}). Usa el espacio de trabajo de Campañas para cancelarla.",
  "request.fenced.withoutId":
    "Ya se inició una Campaña. Usa el espacio de trabajo de Campañas para cancelarla.",
  "request.notice.assessed":
    "Core registró la evaluación. Revisa la propuesta y el plan congelado antes de autorizar.",
  "request.notice.frozen":
    "Core congeló el plan. La aprobación ahora exige el hash exacto del plan que se muestra abajo.",
  "request.notice.approved":
    "Core registró la aprobación. El estado de ejecución se muestra desde la proyección actualizada.",
  "request.notice.message": "Mensaje registrado por Core.",
  "request.notice.followUpStarted":
    "Core registró el mensaje y creó una solicitud de seguimiento.",
  "request.notice.cancelled":
    "Core registró la cancelación de la solicitud. Esto no cancela una Campaña autorizada.",
  "request.next.title": "Siguiente paso",
  "request.autopilot.status":
    "El piloto automático del Lead está evaluando, congelando e iniciando esta solicitud R0 bajo la política autorizada por el propietario. Puedes cancelarla en cualquier momento; no se requiere aprobación por solicitud.",
  "request.next.hint": "Operación propiedad de Core",
  "request.next.assessDescription":
    "Ejecuta la evaluación acotada con la ruta de Lead del perfil congelado. Si Core no tiene un modelo enrutable, devuelve un error explícito de no disponibilidad en lugar de usar una alternativa.",
  "request.next.assess": "Ejecutar evaluación",
  "request.subscription.title": "Confirmación del plan de suscripción",
  "request.subscription.help":
    "Para una suscripción de OpenCode Go, confirma que Extra Usage está desactivado en la consola del proveedor antes de ejecutar una evaluación real.",
  "request.subscription.confirm":
    "Confirmo que Extra Usage está DESACTIVADO para esta suscripción.",
  "request.subscription.save": "Confirmar suscripción",
  "request.subscription.persisted":
    "Extra Usage está confirmado como DESACTIVADO para esta configuración de OpenCode Go desde {date}.",
  "request.subscription.persistedHelp":
    "La confirmación se guarda para esta cuenta y ruta del proveedor. No se vuelve a pedir salvo que cambien la credencial, el endpoint o la declaración.",
  "request.subscription.saveOnce": "Confirmar una vez y guardar",
  "request.subscription.savedOnce": "Confirmación de Extra Usage guardada.",
  "request.subscription.revoke": "Revocar confirmación de Extra Usage",
  "request.subscription.revoked": "Confirmación de Extra Usage revocada.",
  "request.subscription.saving": "Confirmando…",
  "request.subscription.confirmed": "Confirmación de suscripción registrada.",
  "settings.funding.title": "Estado de financiación del proveedor",
  "settings.funding.hint":
    "Evidencia de conexión del proveedor no acotada. No puede decidir una solicitud, conceder despacho ni verificar un derecho emitido por el proveedor.",
  "settings.funding.unavailable":
    "El estado de financiación del proveedor no está disponible en esta compilación de Core.",
  "request.funding.title": "Disponibilidad de financiación",
  "request.funding.hint":
    "Evidencia de admisión propiedad de Core y acotada a la solicitud. No es derecho emitido por el proveedor ni autoriza el despacho por sí misma.",
  "request.funding.loading": "Leyendo la disponibilidad de financiación…",
  "request.funding.unavailable":
    "Esta compilación de Core no expone la proyección de disponibilidad de financiación acotada a la solicitud. El estado no acotado del proveedor no puede decidir esta solicitud y no se infiere ninguna admisión.",
  "request.funding.error":
    "No se pudo leer la disponibilidad de financiación desde Core.",
  "request.funding.unscopedWarning":
    "ESTADO NO ACOTADO: esta respuesta no puede decidir una solicitud. Se requiere evidencia de admisión acotada a la solicitud.",
  "request.funding.admitted":
    "La guarda de admisión de alcance existente de Core se cumple para esta solicitud exacta. La evidencia emitida por el proveedor sigue sin verificarse.",
  "request.funding.notAdmitted":
    "Core no ha admitido esta ruta de solicitud. Revisa la evidencia faltante y el texto de recuperación.",
  "request.funding.scope": "Alcance",
  "request.funding.scopeComplete":
    "Acotado a la solicitud (identidad de intake y Lead presentes)",
  "request.funding.scopeIncomplete": "Alcance de solicitud incompleto",
  "request.funding.intake": "Solicitud de intake",
  "request.funding.lead": "Solicitud de Lead",
  "request.funding.route": "Ruta",
  "request.funding.providerEvidence": "Evidencia emitida por el proveedor",
  "request.funding.providerEvidenceMissing": "NO VERIFICADA",
  "request.funding.guard": "Guarda de alcance de Core",
  "request.funding.guardSatisfied": "Cumplida para este alcance exacto",
  "request.funding.guardNotSatisfied": "No cumplida",
  "request.funding.admission": "Admisión registrada",
  "request.funding.admissionId": "Admisión",
  "request.funding.admissionState": "Estado",
  "request.funding.settingsRevision": "Revisión de configuración",
  "request.funding.validUntil": "Válida hasta",
  "request.funding.extraUsage": "Suposición de Extra Usage",
  "request.funding.confirmedBy": "Confirmada por",
  "request.funding.campaign": "Campaña",
  "request.funding.receipt": "Hash del recibo",
  "request.funding.declarations":
    "Declaraciones de Extra Usage del propietario",
  "request.funding.routes": "Rutas admitidas",
  "request.funding.noAdmission": "No hay una admisión acotada a la solicitud.",
  "request.funding.missingEvidence": "Evidencia faltante o bloqueante",
  "request.funding.noneMissing":
    "No falta evidencia bloqueante para esta admisión exacta.",
  "request.funding.provenance": "Procedencia",
  "request.funding.recovery": "Recuperación",
  "request.funding.table.declaration": "Declaración",
  "request.funding.table.role": "Rol",
  "request.funding.table.provider": "Proveedor",
  "request.funding.table.model": "Modelo",
  "request.funding.table.settingsRevision": "Revisión de configuración",
  "request.funding.table.transport": "Transporte",
  "request.funding.table.valid": "Válida",
  "request.next.assessing": "Evaluando…",
  "request.next.assessingDescription":
    "Core informa de que hay una evaluación en curso. Esta vista no transmite el progreso; se actualiza desde Core.",
  "request.next.refresh": "Actualizar solicitud",
  "request.next.freezeDescription":
    "Core propuso un plan pero no ha congelado su identidad ejecutable. Completa la evaluación para que Core derive y congele el primer ActionSpec antes de la aprobación.",
  "request.next.freeze": "Completar la evaluación y congelar el plan",
  "request.next.freezing": "Congelando…",
  "request.next.readyNoProposal":
    "Core informa de un plan listo sin una propuesta registrada. Actualiza la solicitud o inspecciona el registro de Lead.",
  "request.next.awaitingNoPlan":
    "Core informa de que espera aprobación sin un plan congelado. La aprobación no está disponible; actualiza o inspecciona el registro de Lead.",
  "request.approval.description":
    "Aprobar compone las operaciones existentes de inicio de Lead y autorización de Campaña. Core deriva la ruta del implementador y la autoridad acotada de la revisión exacta del perfil congelado.",
  "request.approval.planHash": "Hash del plan",
  "request.approval.profileRevision": "Revisión del perfil",
  "request.approval.reasonFallback":
    "Core no puede derivar una autorización para este plan.",
  "request.approval.rationale": "Justificación de la aprobación",
  "request.approval.rationaleHelp":
    "Se registra con la autorización. No altera el plan congelado.",
  "request.approval.reviewed":
    "He revisado el alcance congelado, la ruta, el presupuesto y el plan de aceptación.",
  "request.approval.record": "Registrando la aprobación…",
  "request.approval.approve": "Aprobar el plan congelado e iniciar",
  "request.approval.disabled":
    "La aprobación está deshabilitada hasta que Core pueda derivar la autorización.",
  "request.approval.planningDisabled":
    "Completa la revisión del plan en el Director antes de aprobar.",
  "request.planning.incompleteTitle": "Revisión del plan incompleta",
  "request.planning.preparingTitle": "Preparación del plan en curso",
  "request.planning.waitingBody":
    "Los materiales del plan están listos y Core espera la decisión del owner. La revisión pendiente exacta se muestra abajo.",
  "request.planning.rejectedTitle": "Revisión del plan rechazada",
  "request.planning.rejectedBody":
    "Core registró una revisión rechazada o con cambios solicitados. La preparación automática está detenida; se requiere una nueva decisión exacta del owner o una recompilación.",
  "request.planning.stoppedTitle": "Preparación del plan detenida",
  "request.planning.stoppedBody":
    "Core informa de una solicitud bloqueada o fallida. La preparación y el refresco automáticos están detenidos; los hechos faltantes de abajo son el último estado confirmado por Core. Esta vista no cambia la solicitud.",
  "request.planning.stoppedRecovery":
    "Pulsa Reintentar ahora o recupera el foco para releer. No se afirma inicio ni preparación automática mientras Core está detenido.",
  "request.planning.incompleteBody":
    "Core requiere los artefactos de planificación y el plan de participantes antes de iniciar este plan congelado.",
  "request.planning.incompleteBodyAutopilot":
    "Core está preparando los artefactos de planificación y el plan de participantes para esta solicitud autónoma. La autoridad del owner solo se solicita si Core registra una revisión de plan pendiente.",
  "request.planning.participantMissingAutopilot":
    "El plan de participantes aún no está registrado. Core lo registra mientras prepara esta solicitud autónoma.",
  "request.planning.missingArtifacts": "Faltan artefactos: {values}.",
  "request.planning.participantMissing":
    "El plan de participantes no está registrado. Compila el plan y registra el plan de participantes en el Director.",
  "request.planning.participantIncomplete":
    "El plan de participantes no coincide con el plan de revisores congelado: {values}.",
  "request.planning.participantAssignments": "asignaciones de roles de revisor",
  "request.planning.reviewPending":
    "La revisión del plan espera la decisión del owner. Aprueba la revisión exacta del plan en el Director antes de iniciar.",
  "request.planning.reviewNotApproved":
    "La última revisión del plan es {status}; el plan no puede iniciar hasta que una revisión aprobada vincule la revisión actual.",
  "request.planning.openDirector":
    "Abrir la revisión del plan en el Director (Compilar plan / Registrar plan de participantes)",
  "request.planning.environment": "Plan de entorno: {status}.",
  "request.planning.autopilotFreshness":
    "El autopilot posee estos pasos deterministas en Core. Esta solicitud se refresca automáticamente; la preparación de arriba es el estado confirmado por Core y el bloqueo exacto seguirá visible hasta que Core lo resuelva.",
  "request.planning.autopilotWaitingOwner":
    "Core terminó los materiales del plan y espera la decisión del owner. Aprueba la revisión exacta del plan en el Director; Core reanuda la misma solicitud tras la aprobación. El refresco automático está pausado; esta vista relee al recuperar el foco o al pulsar Actualizar.",
  "request.planning.autopilotRejected":
    "Core registró una revisión del plan rechazada o con cambios solicitados. Se requiere una nueva decisión exacta del owner o una recompilación antes de continuar. El refresco automático está pausado; usa Actualizar cuando cambie la decisión.",
  "request.planning.reviewStale":
    "La revisión registrada del plan no vincula la revisión actual. Core no la trata como una decisión vigente del owner; recompila o revisa el plan actual en el Director.",
  "request.pollingPaused":
    "Core no responde a esta solicitud. El refresco automático se pausó tras fallos repetidos; se conserva la última proyección confirmada. Pulsa Reintentar ahora para releerla.",
  "request.approval.environmentRequired":
    "Core requiere un plan de entorno congelado antes de aprobar o iniciar (ENVIRONMENT_PLAN_REQUIRED).",
  "request.planning.unavailable":
    "Core no informó de la preparación de la revisión del plan. Recarga esta solicitud antes de aprobar.",
  "request.execution.title": "Ejecución",
  "request.execution.description":
    "Core informa de una Campaña autorizada. Los estados de Campaña, Ejecución, candidato y Quality Gate siguen siendo hechos separados y se muestran en el espacio de trabajo de Campañas.",
  "request.execution.missing":
    "Core informa de ejecución sin un id de Campaña en esta proyección. Actualiza o inspecciona Campañas.",
  "request.blocked.title": "Solicitud bloqueada",
  "request.blocked.description":
    "Core bloqueó esta solicitud. Se requiere una nueva solicitud si la causa está fuera del plan congelado; los mensajes pueden conservar el contexto del operador.",
  "request.failed.title": "Solicitud fallida",
  "request.failed.description":
    "Core registró un fallo. Revisa el detalle del estado arriba; Office no reintenta en silencio trabajo de pago o con efectos externos.",
  "request.completed.title": "Completada",
  "request.completed.description":
    "Core informa de que esta solicitud está completada. La aceptación de Quality Gate solo se muestra cuando el candidato exacto tiene una decisión ACCEPTED.",
  "request.cancelled.title": "Solicitud cancelada",
  "request.cancelled.description":
    "Core registró un retiro autoritativo en el límite de Lead. Una Campaña autorizada, si existe, tiene su propio estado de cancelación y sigue siendo autoritativa.",
  "request.newRequest": "Iniciar una nueva solicitud",
  "request.campaign.title": "Campaña",
  "request.campaign.open": "Abrir Campaña",
  "request.campaign.gate": "Gate {outcome}",
  "request.campaign.campaign": "Campaña",
  "request.campaign.status": "Estado",
  "request.campaign.authorization": "Autorización",
  "request.campaign.runsCandidates": "Ejecuciones / candidatos",
  "request.campaign.counts": "{runs} / {candidates}",
  "request.notExposed": "No expuesto",
  "request.lead.title": "Plan del Lead",
  "request.lead.summaryTitle": "Resumen del plan",
  "request.lead.summaryEmpty": "Aún no se ha registrado un resumen del plan.",
  "request.lead.summaryError":
    "El resumen del plan no está disponible en este momento.",
  "request.lead.prepare": "Preparar resumen del plan",
  "request.lead.preparing": "Preparando resumen del plan…",
  "request.lead.prepared": "Resumen del plan guardado.",
  "request.lead.prepareError": "No se pudo guardar el resumen del plan.",
  "request.lead.what": "Qué",
  "request.lead.changes": "Cambios",
  "request.lead.toolsToInstall": "Herramientas a instalar",
  "request.lead.verification": "Verificación",
  "request.lead.risk": "Riesgo",
  "request.lead.externalEffects": "Efectos externos",
  "request.lead.budget": "Presupuesto",
  "request.lead.none": "Ninguno",
  "request.lead.verificationDerived":
    "{count} comprobaciones de propuesta definidas",
  "request.lead.verificationPending": "pendiente",
  "request.lead.riskDerived": "autónomo según el estatuto del proyecto",
  "request.lead.questionsTitle": "Preguntas para ti",
  "request.lead.questionsEmpty": "No hay preguntas del Lead.",
  "request.lead.questionsError":
    "Las preguntas del Lead no están disponibles en este momento.",
  "request.lead.statusAsked": "Esperando respuesta",
  "request.lead.statusAnswered": "Respondida",
  "request.lead.statusCancelled": "Cancelada",
  "request.lead.answerLabel": "Tu respuesta",
  "request.lead.answerPlaceholder": "Escribe tu respuesta",
  "request.lead.choicePlaceholder": "Elige una opción",
  "request.lead.answerRequired": "Introduce una respuesta antes de enviar.",
  "request.lead.submitAnswer": "Enviar respuesta",
  "request.lead.submittingAnswer": "Enviando…",
  "request.lead.answerError": "No se pudo guardar la respuesta.",
  "request.lead.answeredNotice": "Respuesta guardada.",
  "request.lead.yourAnswer": "Tu respuesta: {answer}",
  "request.conversation.title": "Conversación",
  "request.conversation.count": "{count} mensaje(s)",
  "request.conversation.description":
    "Contexto duradero del operador. Los mensajes nunca modifican un plan congelado; una enmienda material requiere una nueva solicitud.",
  "request.conversation.emptyTitle": "Aún no hay mensajes",
  "request.conversation.emptyDescription":
    "Usa el compositor para añadir contexto duradero a esta solicitud.",
  "request.conversation.roleOperator": "Operador",
  "request.conversation.roleSystem": "Sistema",
  "request.conversation.messageLabel": "Enviar un mensaje a la Factory",
  "request.conversation.messagePlaceholder":
    "Añade contexto del operador o una pregunta",
  "request.conversation.send": "Enviar mensaje",
  "request.conversation.sending": "Enviando…",
  "request.conversation.frozen":
    "El plan ejecutable está congelado. Core no acepta enmiendas aquí; inicia una nueva solicitud para cambiar el objetivo o el plan.",
  "request.conversation.terminal":
    "Core informa de que esta solicitud es terminal, por lo que aquí no se ofrecen mensajes nuevos.",
  "request.conversation.followUpDescription":
    "Este hilo está completo. Enviar un mensaje inicia una nueva solicitud de seguimiento en el mismo Proyecto y perfil. Recibe una evaluación, plan, congelación de entorno/especificación y Campaign nuevos; nunca reutiliza el plan, candidato o Campaign del padre.",
  "request.conversation.followUpLabel": "Iniciar una solicitud de seguimiento",
  "request.conversation.followUpPlaceholder":
    "Describe el siguiente objetivo para el seguimiento",
  "request.conversation.startFollowUp": "Iniciar seguimiento",
  "request.conversation.followUpCreated":
    "Core creó la solicitud de seguimiento con estado",
  "request.conversation.followUpExists":
    "Este hilo ya tiene una solicitud de seguimiento. Continúa en el seguimiento.",
  "request.conversation.openFollowUp": "Abrir seguimiento",
  "request.followUp.policyRequired":
    "Core rechazó el seguimiento: la política de ejecución confirmada por el propietario del padre ya no coincide con este Proyecto, perfil o alcance. Vuelve a habilitar la política o inicia una nueva solicitud; Core no reutilizará la concesión de otro principal.",
  "request.followUp.exists":
    "Este hilo ya tiene una solicitud de seguimiento. Ábrela para continuar.",
  "request.followUp.principalMismatch":
    "Core rechazó el seguimiento: solo el principal que confirmó la política de ejecución del padre puede continuarlo. Core no reutilizará la concesión de otro principal; continúa con el principal original o inicia una nueva solicitud.",
  "request.conversation.followUpFrom": "Seguimiento de",
  "request.details.title": "Detalles de la solicitud",
  "request.details.request": "Solicitud",
  "request.details.project": "Proyecto",
  "request.details.profile": "Perfil",
  "request.details.revision": "Revisión {revision}",
  "request.details.action": "Acción",
  "request.details.delegation": "Delegación",
  "request.details.leadRequest": "Solicitud de Lead",
  "request.details.created": "Creada",
  "request.details.updated": "Actualizada",
  "request.cancel.title": "Cancelar solicitud",
  "request.cancel.description":
    "Registra un retiro autoritativo en el límite de Lead. No cancela una Campaña autorizada.",
  "request.cancel.open": "Cancelar esta solicitud…",
  "request.cancel.close": "Cerrar la cancelación",
  "request.cancel.reason": "Motivo de la cancelación",
  "request.cancel.confirm": "Confirmar cancelación",
  "request.cancel.cancelling": "Cancelando…",
  "request.details.aria": "Detalles de la solicitud",
  "request.assessment.title": "Evaluación",
  "request.assessment.hint": "Evaluación semántica registrada por Core",
  "request.assessment.emptyTitle": "No hay evaluación registrada",
  "request.assessment.emptyDescription":
    "Core registra una evaluación después de ejecutar la ruta de Lead. Es orientativa y no autoriza una Campaña.",
  "request.assessment.intent": "Intención",
  "request.assessment.complexity": "Complejidad",
  "request.assessment.effort": "Esfuerzo",
  "request.assessment.suggestedNextAction": "Siguiente acción sugerida",
  "request.assessment.changeImpact": "Impacto del cambio",
  "request.assessment.validationNeeds": "Necesidades de validación",
  "request.assessment.knowledgeGaps": "Lagunas de conocimiento",
  "request.assessment.assumptions": "Supuestos",
  "request.assessment.uncertainty": "Incertidumbre",
  "request.assessment.evidenceRefs": "Referencias de evidencia",
  "request.assessment.footnote":
    "La evaluación es un juicio asistido por modelo. La política de Core, el plan congelado y la autorización siguen siendo autoritativos.",
  "request.values.noneRecorded": "Ninguno registrado",

  "environment.title": "Plan de entorno",
  "environment.none": "Sin plan de entorno",
  "environment.required": "Requerido para ejecutar",
  "environment.emptyTitle": "No hay plan de entorno registrado",
  "environment.emptyDescription":
    "Core compila el entorno desde el commit base exacto antes de autorizar la Campaign. La ejecución y las comprobaciones se rechazan sin un plan congelado; no se sustituye por una imagen de lenguaje.",
  "environment.planId": "Id del plan",
  "environment.planHash": "SHA-256 del plan",
  "environment.revision": "Revisión",
  "environment.risk": "Clase de riesgo",
  "environment.source": "Origen",
  "environment.baseCommit": "Commit base",
  "environment.conventionsHash": "SHA-256 de convenciones",
  "environment.blockers.title": "Bloqueos del entorno",
  "environment.constraints.action":
    "Añade restricciones explícitas de entorno (nixpkgs, paquetes, servicios, navegadores o recursos) a una nueva solicitud, o confirma un entorno de proyecto fijado.",
  "environment.recompile.title": "Recompilar plan o entorno",
  "environment.recompile.description":
    "Crea una nueva revisión inmutable antes de que se vincule la ejecución. Las filas anteriores del plan, entorno y especificación no cambian; el nuevo entorno debe ser revisado de nuevo por el Lead.",
  "environment.recompile.rationaleLabel": "Justificación del operador",
  "environment.recompile.rationalePlaceholder":
    "¿Por qué se requiere una nueva revisión?",
  "environment.recompile.rationaleHelp":
    "8–2000 caracteres. La justificación y las revisiones anterior/nueva se registran en la auditoría.",
  "environment.recompile.planAction": "Recompilar plan",
  "environment.recompile.environmentAction": "Recompilar entorno",
  "environment.recompile.planHelp":
    "Vuelve a ejecutar la selección de stack y recompila el plan, entorno, skills y DoD desde el WorkGraph guardado. No puede sustituir en silencio una especificación vinculada ni una Campaign en ejecución.",
  "environment.recompile.environmentHelp":
    "Recompila solo el entorno desde la propuesta de stack y las restricciones registradas. Los artefactos del plan no cambian.",
  "environment.recompile.auditNote":
    "Es una acción explícita del operador, no un reintento automático. Registra el estado/revisión/hash de especificación anterior y el actor.",
  "environment.recompile.bound":
    "Ya hay una Campaign o una especificación vinculada a esta solicitud. La recompilación se oculta porque no puede sustituir un entorno en ejecución ni una decisión del propietario.",
  "environment.recompile.planSuccess":
    "Se compiló una nueva revisión del plan. Revísala antes de ejecutar.",
  "environment.recompile.environmentSuccess":
    "Se compiló una nueva revisión del entorno. Requiere revisión del Lead antes de ejecutar.",
  "environment.recompile.error": "La recompilación falló.",
  "environment.yes": "Sí",
  "environment.no": "No",
  "environment.detection.title": "Evidencia de detección",
  "environment.detection.description":
    "Manifiestos, lockfiles, pines de entorno y comandos de CI confirmados en el commit base exacto. El árbol de trabajo y el texto del modelo no son evidencia.",
  "environment.detection.empty":
    "No se detectaron archivos de convenciones confirmados.",
  "environment.detection.caption": "Evidencia de convenciones del proyecto",
  "environment.detection.path": "Ruta",
  "environment.detection.kind": "Tipo",
  "environment.detection.precedence": "Precedencia",
  "environment.detection.pins": "Pines",
  "environment.conflicts.title": "Convenciones en conflicto",
  "environment.selected.title": "Entorno seleccionado",
  "environment.selected.toolchains": "Toolchains",
  "environment.selected.packages": "Paquetes",
  "environment.selected.services": "Servicios",
  "environment.selected.browsers": "Navegadores",
  "environment.selected.none": "Ninguno",
  "environment.selected.nixpkgs": "nixpkgs fijado",
  "environment.selected.allowUnfree": "allowUnfree",
  "environment.selected.resources": "Límites de recursos",
  "environment.selected.resourceValue":
    "{cpu} CPU · {memory} MiB de memoria · {timeout}s de compilación",
  "environment.selected.network": "Política de red",
  "environment.license.title": "Puerta de licencias",
  "environment.license.description":
    "Cada paquete declarado lleva una expresión SPDX y atribución. Las licencias desconocidas o denegadas bloquean el plan; un paquete no libre requiere una anulación exacta del propietario.",
  "environment.license.empty": "No hay licencias de paquetes declaradas.",
  "environment.license.caption": "Inventario de licencias",
  "environment.license.name": "Paquete",
  "environment.license.version": "Versión",
  "environment.license.license": "Licencia",
  "environment.license.unfree": "No libre",
  "environment.license.override": "Anulación del propietario",
  "environment.license.blockersTitle": "Bloqueos de licencia",
  "environment.builder.title": "Constructor",
  "environment.builder.status": "Estado del constructor",
  "environment.builder.image": "Imagen",
  "environment.builder.digest": "Digest",
  "environment.builder.receipt": "Último recibo de compilación",
  "environment.builder.noReceipt": "No hay recibo de compilación correcto",
  "environment.review.title": "Decisión de planificación del Lead",
  "environment.review.principal": "Principal del Lead",
  "environment.review.recordedBy": "Registrado por",
  "environment.review.decidedAt": "Decidido",
  "environment.review.model": "Modelo Lead",
  "environment.review.reservation": "Reserva del modelo",
  "environment.review.notAuthority":
    "La decisión de planificación del Lead es evidencia registrada. La validación, licencias y congelación de Core siguen siendo autoritativas, y esta decisión no concede autoridad de ejecución, credenciales ni entrega.",
  "environment.review.pending":
    "Aún no hay una decisión de planificación del Lead.",
  "environment.review.rationale": "Motivo de la revisión del Lead",
  "environment.review.rationaleHelp":
    "Al menos 8 caracteres. La decisión vincula el hash y la revisión exactos mostrados arriba.",
  "environment.review.trigger": "Solicitar revisión del entorno al Lead",
  "environment.review.approve": "Aprobar plan de entorno",
  "environment.review.requestChanges": "Solicitar cambios",
  "environment.review.reject": "Rechazar plan de entorno",
  "environment.review.actionHelp":
    "Core pide a la ruta Lead congelada que revise esta revisión exacta del plan. El operador desencadena la llamada pero no elige la decisión; se registra la decisión tipada del modelo Lead y Core sigue validando y congelando.",
  "environment.review.success": "La revisión de entorno del Lead terminó.",
  "environment.review.error": "No se pudo registrar la decisión de entorno.",
  "environment.review.rationaleRequired":
    "Introduce primero un motivo acotado.",
  "environment.spec.title": "Especificación de entorno congelada",
  "environment.spec.hash": "SHA-256 de la especificación",
  "environment.spec.frozenAt": "Congelada",
  "environment.spec.flakeLock": "SHA-256 de flake.lock",
  "environment.spec.devenvLock": "SHA-256 de devenv.lock",
  "environment.spec.licenses": "SHA-256 del inventario de licencias",
  "environment.spec.sbom": "SHA-256 del SBOM",
  "environment.spec.immutable":
    "Una especificación congelada es inmutable. Un cambio posterior crea una nueva revisión del plan y una nueva especificación; nunca reescribe esta.",
  "environment.status.frozen": "Congelado",
  "environment.status.leadApproved": "Aprobado por Lead",
  "environment.status.coreValidated": "Validado por Core",
  "environment.status.blocked": "Bloqueado",
  "environment.status.rejected": "Rechazado",
  "environment.status.missing": "Ausente",
  "environment.status.draft": "Borrador",

  "request.plan.title": "Plan",
  "request.plan.frozen": "Congelado",
  "request.plan.notFrozen": "Sin congelar",
  "request.plan.none": "No hay plan registrado",
  "request.plan.description":
    "Core congeló esta identidad exacta del plan. La aprobación y la autorización de Campaña deben coincidir con ella.",
  "request.plan.planHash": "Hash del plan",
  "request.plan.technical": "Identidad técnica",
  "request.plan.configHash": "Hash de configuración",
  "request.plan.delegationHash": "Hash de delegación",
  "request.plan.proposal": "Propuesta",
  "request.plan.frozenAt": "Congelado",
  "request.plan.notFrozenDescription":
    "Core registró una propuesta pero no un plan congelado. La aprobación no está disponible hasta que Core congele el plan y exponga su hash.",
  "request.plan.emptyTitle": "No se propuso ningún plan",
  "request.plan.emptyDescription":
    "Un plan congelado aparece aquí después de que Core evalúe la solicitud. La propuesta del modelo nunca concede autoridad por sí sola.",
  "request.plan.frozenContent": "Contenido del plan congelado",
  "request.plan.proposedPlan": "Plan propuesto",
  "request.plan.workUnitOne": "{count} unidad de trabajo",
  "request.plan.workUnitOther": "{count} unidades de trabajo",
  "request.plan.objective": "Objetivo",
  "request.plan.classRisk": "Clase / riesgo",
  "request.plan.qualityProfile": "Perfil de calidad",
  "request.plan.route": "Ruta",
  "request.plan.bounds": "Límites de ejecución",
  "request.plan.checks": "Comprobaciones",
  "request.plan.assumptions": "Supuestos",
  "request.plan.risks": "Riesgos",
  "request.plan.workUnits": "Unidades de trabajo",
  "request.plan.dependsOn": "Depende de",
  "request.plan.allowedPaths": "Rutas permitidas",
  "request.plan.capabilities": "Capacidades",
  "request.plan.boundsValue":
    "{sessions} sesiones · {parallel} en paralelo · {wallClock}s de tiempo real · {repairCycles} ciclos de reparación",
  "request.plan.checksValue":
    "{acceptance} de aceptación · {negative} negativas",
  "request.plan.noWorkUnits": "No hay unidades de trabajo registradas.",
  "request.plan.workGraphUnits": "Unidades del WorkGraph",
  "request.plan.unitStatus": "Estado",
  "request.plan.workGraphNotPlanned": "WORK_GRAPH_NOT_PLANNED",
  "request.plan.plannerPendingTitle": "Planner pendiente.",
  "request.plan.plannerPendingDescription":
    "El Lead coordina y ya no redacta unidades ejecutables. Core espera un WorkGraph validado del Planner, así que todavía no existe unidad, Campaign ni start.",

  "stageTelemetry.title": "Telemetría de etapas",
  "stageTelemetry.description":
    "Observado en registros durables de Core. Los tiempos y el uso desconocidos no se estiman.",
  "stageTelemetry.refresh": "Actualizar telemetría",
  "stageTelemetry.loading": "Cargando telemetría de etapas…",
  "stageTelemetry.errorTitle": "Telemetría de etapas no disponible",
  "stageTelemetry.errorBody":
    "Core no devolvió la proyección de telemetría de etapas.",
  "stageTelemetry.invalidPayload":
    "Core devolvió una carga de telemetría de etapas inválida: {reason}.",
  "stageTelemetry.unavailableTitle":
    "La telemetría de etapas no está disponible",
  "stageTelemetry.unavailableBody":
    "Esta compilación de Core no expone la ruta de solo lectura de telemetría de etapas. No se infiere ningún dato.",
  "stageTelemetry.emptyTitle": "Aún no hay telemetría de etapas",
  "stageTelemetry.emptyDescription":
    "La telemetría aparece cuando Core registra una ejecución durable para esta Campaña.",
  "stageTelemetry.coverageLabel": "Cobertura de telemetría",
  "stageTelemetry.coverage.complete": "Lectura completa",
  "stageTelemetry.coverage.partial": "Lectura parcial",
  "stageTelemetry.coverage.unknown": "Desconocida",
  "stageTelemetry.coverageIncomplete":
    "La cobertura de telemetría está incompleta",
  "stageTelemetry.coverageIncompleteBody":
    "Faltan valores o están truncados. Se muestran como desconocidos en lugar de estimarse.",
  "stageTelemetry.coverageReasons": "Limitaciones de cobertura",
  "stageTelemetry.truncatedTitle": "La lectura de telemetría se truncó",
  "stageTelemetry.truncatedBody":
    "Al menos una lectura acotada se truncó; los contadores y subtotales son cotas inferiores.",
  "stageTelemetry.ledgerSequence": "Secuencia #{sequence}",
  "stageTelemetry.staleTitle": "Mostrando la última telemetría cargada.",
  "stageTelemetry.staleBody":
    "Falló la actualización más reciente. Última secuencia cargada: #{sequence}. No es una vista en vivo.",
  "stageTelemetry.stagesTitle": "Etapas",
  "stageTelemetry.stagesEmpty": "No se registraron etapas para esta ejecución.",
  "stageTelemetry.stageName": "Etapa",
  "stageTelemetry.status.noRun": "Sin ejecutar",
  "stageTelemetry.status.skipped": "Omitida",
  "stageTelemetry.status.waiting": "En espera",
  "stageTelemetry.status.succeeded": "Completada",
  "stageTelemetry.stageStarted": "Inicio",
  "stageTelemetry.stageFinished": "Fin",
  "stageTelemetry.stageDuration": "Duración observada",
  "stageTelemetry.timingBasis": "Base temporal",
  "stageTelemetry.timing.record": "Registro",
  "stageTelemetry.timing.event": "Transición de evento",
  "stageTelemetry.timing.mixed": "Mixta",
  "stageTelemetry.timing.unknown": "Desconocida",
  "stageTelemetry.stageWait": "Espera registrada",
  "stageTelemetry.wait.none": "Ninguna",
  "stageTelemetry.wait.operator": "Operador",
  "stageTelemetry.wait.worker": "Worker",
  "stageTelemetry.wait.lease": "Lease",
  "stageTelemetry.wait.model": "Modelo",
  "stageTelemetry.wait.recovery": "Recuperación",
  "stageTelemetry.wait.external": "Externa",
  "stageTelemetry.cleanupLabel": "Limpieza",
  "stageTelemetry.cleanup.notApplicable": "No aplicable",
  "stageTelemetry.cleanup.confirmed": "Confirmada",
  "stageTelemetry.cleanup.pending": "Pendiente",
  "stageTelemetry.cleanup.unconfirmed": "Sin confirmar",
  "stageTelemetry.records": "Observaciones registradas",
  "stageTelemetry.retries": "Reintentos",
  "stageTelemetry.expectedRecords": "Recibos de revisor esperados",
  "stageTelemetry.recordId": "Registro",
  "stageTelemetry.runId": "Ejecución",
  "stageTelemetry.attemptId": "Intento",
  "stageTelemetry.candidateId": "Candidato",
  "stageTelemetry.causeLabel": "Causa",
  "stageTelemetry.sourceStatus": "Estado de origen",
  "stageTelemetry.stageAccepted": "Gate aceptado",
  "stageTelemetry.stageInconsistent": "Registro inconsistente",
  "stageTelemetry.stageTruncated": "Truncada",
  "stageTelemetry.recovery.title": "Recuperación y esperas",
  "stageTelemetry.recovery.openHolds": "Retenciones abiertas",
  "stageTelemetry.recovery.stagnant": "Checkpoints estancados",
  "stageTelemetry.recovery.diagnose": "Decisiones de diagnóstico",
  "stageTelemetry.recovery.replan": "Decisiones de replanificación",
  "stageTelemetry.recovery.escalate": "Decisiones de escalado",
  "stageTelemetry.recovery.awaitingAuthorization": "Esperando autorización",
  "stageTelemetry.recovery.awaitingReconciliation": "Esperando reconciliación",
  "stageTelemetry.recovery.latestCheckpoint": "Último checkpoint",
  "stageTelemetry.recovery.holdsTitle": "Retenciones abiertas",
  "stageTelemetry.recovery.truncated":
    "Los registros de recuperación se truncaron; los contadores son cotas inferiores.",
  "stageTelemetry.usage.title": "Llamadas al modelo observadas",
  "stageTelemetry.usage.loading": "Cargando uso observado…",
  "stageTelemetry.usage.empty":
    "No hay uso de etapas disponible para esta Campaña.",
  "stageTelemetry.usage.stale":
    "El uso corresponde a la última secuencia cargada #{sequence}.",
  "stageTelemetry.usage.coverageLabel": "Cobertura de uso",
  "stageTelemetry.usage.attribution": "Atribución",
  "stageTelemetry.usage.known": "Conocido",
  "stageTelemetry.usage.partial": "Parcial",
  "stageTelemetry.usage.unknown": "Desconocido",
  "stageTelemetry.usage.notApplicable": "No aplicable",
  "stageTelemetry.usage.calls": "Llamadas",
  "stageTelemetry.usage.measured": "Medidas",
  "stageTelemetry.usage.unknownCalls": "Llamadas desconocidas",
  "stageTelemetry.usage.pendingCalls": "Llamadas pendientes",
  "stageTelemetry.usage.releasedCalls": "Llamadas liberadas",
  "stageTelemetry.usage.input": "Tokens de entrada (subtotal medido)",
  "stageTelemetry.usage.output": "Tokens de salida (subtotal medido)",
  "stageTelemetry.usage.cost": "Coste (subtotal medido)",
  "stageTelemetry.usage.measuredSubtotalNote":
    "Las columnas de tokens y coste son subtotales medidos, nunca totales completos.",
  "stageTelemetry.usage.noProviderStages":
    "No se registró ninguna etapa con llamadas a proveedor para esta Campaña.",
  "stageTelemetry.usage.truncatedNote":
    "Esta tabla incluye lecturas truncadas; los contadores y subtotales son cotas inferiores.",
  "stageTelemetry.usage.partialNote":
    "Las llamadas desconocidas o parcialmente medidas no se cuentan como cero.",
  "stageTelemetry.usage.zeroUnmeasuredNote":
    "No se observaron llamadas, pero la fuente no confirmó cero. Es desconocido, no un cero observado.",
  "stageTelemetry.attribution.providerFree":
    "Sin llamada a proveedor por diseño",
  "stageTelemetry.attribution.complete": "Completa",
  "stageTelemetry.attribution.incomplete": "Incompleta",
  "stageTelemetry.reason.usageUnmeasured":
    "Algunas llamadas no tienen uso medido.",
  "stageTelemetry.reason.truncated": "La lectura se truncó.",
  "stageTelemetry.reason.missingTiming":
    "Una etapa terminada no tiene hora de fin registrada.",
  "stageTelemetry.reason.noDurableRun": "No se registró una ejecución durable.",
  "stageTelemetry.reason.inconsistent":
    "Se encontraron registros durables contradictorios.",
  "stageTelemetry.duration.ms": "{value} ms",
  "stageTelemetry.duration.seconds": "{value} s",
  "stageTelemetry.duration.minutes": "{value} min",

  "request.trace.title": "Traza del flujo de trabajo",
  "request.trace.description":
    "Eventos duraderos acotados y redactados, junto con la proyección determinista de repetición de la última ejecución de este flujo. Los eventos se ordenan por secuencia duradera.",
  "request.trace.updated": "Actualizado {date}",
  "request.trace.refresh": "Actualizar traza",
  "request.trace.loading": "Cargando la traza del flujo…",
  "request.trace.errorTitle": "Traza del flujo no disponible",
  "request.trace.error": "No se pudo cargar la traza del flujo de trabajo.",
  "request.trace.retry": "Reintentar traza",
  "request.trace.retryNow": "Reintentar ahora",
  "request.trace.offline":
    "Se muestra la última traza cargada el {loadedAt}. Falló la actualización: {error}",
  "request.trace.emptyTitle": "Aún no hay una ejecución del flujo",
  "request.trace.emptyDescription":
    "La traza aparece cuando Core crea una ejecución duradera del flujo para esta solicitud.",
  "request.trace.run": "Ejecución",
  "request.trace.state": "Estado duradero",
  "request.trace.revision": "Revisión",
  "request.trace.finalState": "Estado final reproducido",
  "request.trace.outcome": "Resultado de la repetición",
  "request.trace.outcomeRejected": "Desconocido — repetición rechazada",
  "request.trace.outcomeUnknown": "Desconocido",
  "request.trace.terminal": "Terminal",
  "request.trace.inProgress": "En curso",
  "request.trace.eventCount": "Eventos",
  "request.trace.eventCountValue": "{events} mostrados · límite {limit}",
  "request.trace.alertsTitle": "Alertas de repetición",
  "request.trace.alertsAria": "Alertas de repetición del flujo",
  "request.trace.alertsEmpty": "No se registraron anomalías de repetición.",
  "request.trace.sequence": "Secuencia {sequence}",
  "request.trace.stepsTitle": "Traza de pasos",
  "request.trace.stepsCountValue": "{count} paso(s) · límite {limit}",
  "request.trace.stepsEmpty": "No hay pasos duraderos registrados.",
  "request.trace.stepsTruncated":
    "Se muestran los {limit} pasos más recientes porque la traza de pasos está acotada. Los pasos anteriores pueden faltar.",
  "request.trace.stepOpen": "Abierto en la repetición",
  "request.trace.stepKind": "Tipo",
  "request.trace.stepAttempt": "Intento",
  "request.trace.stepUpdated": "Actualizado",
  "request.trace.stepSequence": "Último evento",
  "request.trace.eventLogTitle": "Registro de eventos",
  "request.trace.eventLogHint": "Ordenado por secuencia duradera",
  "request.trace.eventLogEmpty": "No hay eventos duraderos registrados.",
  "request.trace.eventLogAria": "Registro de eventos del flujo",
  "request.trace.noPayload": "No hay carga útil visualizable.",
  "request.trace.payloadHash": "SHA-256 de la carga útil: {hash}",
  "request.trace.replayRejected": "Repetición rechazada.",
  "request.trace.replayRejectedHint":
    "El registro duradero es ambiguo o incompleto. No se inventó ningún estado; revisa el registro de eventos y las alertas.",
  "request.trace.truncated":
    "Se muestran los {limit} eventos más recientes porque la traza está acotada. Los eventos anteriores pueden faltar; las anomalías de repetición pueden deberse al prefijo omitido.",
  "request.trace.alert.DUPLICATE_SEQUENCE": "Secuencia duplicada",
  "request.trace.alert.MISSING_TRANSITION": "Transición faltante",
  "request.trace.alert.OPEN_STEP": "Paso abierto",
  "request.trace.alert.TERMINAL_STATE": "Estado terminal",
  "request.trace.alert.NON_TERMINAL_STATE": "En curso",
  "request.trace.alert.TRACE_TRUNCATED": "Traza truncada",
  "request.trace.alert.STEP_TRUNCATED": "Traza de pasos truncada",
  "request.trace.alert.REPLAY_REJECTED": "Repetición rechazada",
  "request.trace.alert.STATE_DIVERGENCE": "Divergencia de estado",
  "request.trace.alert.NO_EVENTS": "Sin eventos",
  "request.trace.alert.MALFORMED_EVENT": "Evento mal formado",
  "request.trace.alert.duplicateDetail":
    "La secuencia {sequence} aparece {count} vez/veces con contenido idéntico.",
  "request.trace.alert.missingTransitionDetail":
    "Secuencia {sequence}: se esperaba {expected}, se observó {observed}.",
  "request.trace.alert.openStepDetail":
    "{stepId} sigue pendiente o en ejecución.",
  "request.trace.alert.stateDivergenceDetail":
    "Estado duradero {expected}; la repetición observó {observed}.",
  "request.trace.alert.malformedEventDetail":
    "La secuencia {sequence} no es un evento de flujo completo.",
  "request.trace.alert.truncatedDetail":
    "Los eventos más antiguos quedan fuera del límite solicitado.",
  "request.trace.alert.stepsTruncatedDetail":
    "Los pasos duraderos más antiguos quedan fuera del límite solicitado.",
  "request.trace.alert.rejectedDetail":
    "La proyección pura de repetición rechazó este registro.",
  "request.trace.alert.noEventsDetail":
    "La ejecución no tiene eventos duraderos.",
  "request.trace.alert.terminalDetail":
    "La repetición alcanzó un estado terminal del flujo.",
  "request.trace.alert.nonTerminalDetail":
    "La repetición no alcanzó un estado terminal del flujo.",

  "actions.title": "Acciones",
  "actions.description":
    "Una Acción congela el objetivo, la ruta del proveedor, las rutas permitidas y las comprobaciones exactas a las que se vinculan las Ejecuciones posteriores y la verificación independiente. La ruta del proveedor debe configurarse en Configuración para la ejecución real.",
  "actions.error.load": "No se pudieron cargar las Acciones.",
  "actions.error.emptyCommand":
    "Cada comprobación necesita un comando no vacío.",
  "actions.error.checkRequired":
    "Se requiere al menos una comprobación congelada para la verificación independiente.",
  "actions.error.create": "No se pudo crear la Acción.",
  "actions.notice.created": "Acción {id} creada con especificación {spec}.",
  "actions.needProject": "Registra un Proyecto antes de crear una Acción.",
  "actions.openProjects": "Abrir Proyectos",
  "actions.new.title": "Nueva Acción",
  "actions.project": "Proyecto",
  "actions.objective": "Objetivo",
  "actions.objective.placeholder": "¿Qué debe hacer la Factory?",
  "actions.provider": "Proveedor",
  "actions.model": "Modelo",
  "actions.paths": "Rutas permitidas del repositorio (separadas por comas)",
  "actions.paths.placeholder": "src, tests",
  "actions.defaultCheck.functional": "el contenido del candidato está presente",
  "actions.defaultCheck.negative": "el contenido ausente se rechaza",
  "actions.checks.title": "Comprobaciones congeladas",
  "actions.checks.help":
    "Los comandos se ejecutan con un entorno limpio en un contenedor hijo sin red. Entrecomilla los argumentos que contengan espacios. La verificación requiere al menos una comprobación ejecutable.",
  "actions.check.legend": "Comprobación {index}",
  "actions.check.id": "ID",
  "actions.check.kind": "Tipo",
  "actions.check.description": "Descripción",
  "actions.check.command": "Comando",
  "actions.check.expectExit": "Código de salida esperado",
  "actions.check.timeout": "Tiempo límite (segundos)",
  "actions.check.preview": "Vista previa:",
  "actions.removeCheck": "Quitar comprobación",
  "actions.addCheck": "Añadir comprobación",
  "actions.create": "Crear Acción",
  "actions.creating": "Creando…",
  "actions.all": "Todas las Acciones ({count})",
  "actions.empty": "Aún no hay Acciones.",
  "actions.table.label": "Acciones",
  "actions.table.id": "ID",
  "actions.table.project": "Proyecto",
  "actions.table.objective": "Objetivo",
  "actions.table.route": "Ruta",
  "actions.table.risk": "Riesgo",
  "actions.table.status": "Estado",
  "actions.table.checks": "Comprobaciones",
  "actions.table.spec": "Especificación",
  "actions.table.created": "Creada",
  "actions.table.paths": "rutas {paths}",

  "actionDetail.error.load": "No se pudo cargar la Acción.",
  "actionDetail.notFoundTitle": "Acción no encontrada",
  "actionDetail.notFoundDescription":
    "No hay ninguna Acción {id} registrada en Core.",
  "actionDetail.back": "Volver a Acciones",
  "actionDetail.loading": "Cargando la Acción…",
  "actionDetail.title": "Acción {id}",
  "actionDetail.risk": "Riesgo {risk}",
  "actionDetail.specTitle": "Especificación congelada",
  "actionDetail.specHash": "espec. {id}",
  "actionDetail.project": "Proyecto",
  "actionDetail.route": "Ruta",
  "actionDetail.baseCommit": "Commit base",
  "actionDetail.riskClass": "Clase de riesgo",
  "actionDetail.allowedPaths": "Rutas permitidas",
  "actionDetail.relationships": "Relaciones",
  "actionDetail.relationshipsHint": "Proyecciones de Core de solo lectura",
  "actionDetail.campaigns": "Campañas",
  "actionDetail.leadRequests": "Solicitudes de Lead",
  "actionDetail.delegations": "Delegaciones del proyecto",
  "actionDetail.campaignLinked": "Campaña {id}",
  "actionDetail.noCampaign": "No hay Campaña vinculada",
  "actionDetail.delegationsList": "Delegaciones del proyecto:",
  "actionDetail.checks": "Comprobaciones congeladas ({count})",
  "actionDetail.checksHint": "Vinculadas a cada candidato",
  "actionDetail.noChecksTitle": "No hay comprobaciones",
  "actionDetail.noChecksDescription":
    "Esta Acción no puede producir un candidato aceptado sin comprobaciones independientes.",
  "actionDetail.table.label": "Comprobaciones congeladas",
  "actionDetail.table.id": "ID",
  "actionDetail.table.kind": "Tipo",
  "actionDetail.table.command": "Comando",
  "actionDetail.table.expect": "Esperado",
  "actionDetail.table.timeout": "Tiempo límite",
  "actionDetail.timeoutValue": "{seconds}s",

  "campaigns.title": "Campañas",
  "campaigns.description":
    "Una Campaña comienza bloqueada, requiere autorización explícita del fixture R0 y después admite una Ejecución y un Intento.",
  "campaigns.error.load": "No se pudieron cargar las Campañas.",
  "campaigns.descriptionSimplified":
    "Trabajo iniciado por el Lead. Abre una Campaña para ver su plan, cambios, evidencia de revisión y Puerta.",
  "campaigns.updated": "Actualizado {date}",
  "campaigns.newRequest": "Nueva solicitud",
  "campaigns.filter.project": "Proyecto",
  "campaigns.filter.allProjects": "Todos los Proyectos",
  "campaigns.loading": "Cargando Campañas…",
  "campaigns.emptyTitle": "Aún no hay Campañas",
  "campaigns.emptyDescription":
    "Describe un resultado en el chat; el Lead preparará un plan y pedirá tu aprobación antes de empezar.",
  "campaigns.startRequest": "Iniciar una solicitud",
  "campaigns.untitled": "Campaña sin objetivo registrado",
  "campaigns.unknownProject": "Proyecto no disponible",
  "campaigns.updatedShort": "Actualizada {date}",
  "campaigns.open": "Abrir",
  "campaigns.state.blockedAuthorization": "Requiere autorización",
  "campaigns.state.authorized": "En curso",
  "campaigns.state.accepted": "Aceptada",
  "campaigns.state.repairRequired": "Requiere reparación",
  "campaigns.state.cancelled": "Cancelada",
  "campaigns.state.failed": "Fallida",
  "campaigns.state.unknown": "Desconocida",
  "campaigns.error.create": "No se pudo crear la Campaña.",
  "campaigns.error.authorize": "No se pudo autorizar el fixture.",
  "campaigns.error.queueRun": "No se pudo encolar la Ejecución.",
  "campaigns.error.refresh":
    "No se pudieron actualizar las Campañas tras la cancelación.",
  "campaigns.notice.created": "Campaña {id} creada ({status}).",
  "campaigns.notice.authorized": "Campaña {id} autorizada como {risk} {mode}.",
  "campaigns.notice.queued":
    "Ejecución {id} encolada. Abre Ejecuciones para encolar su Intento.",
  "campaigns.notice.cancelled":
    "La Campaña {id} está {status}. Core registra la cancelación; la terminación del proveedor puede quedar sin confirmar.",
  "campaigns.needAction": "Crea una Acción antes de iniciar una Campaña.",
  "campaigns.openActions": "Abrir Acciones",
  "campaigns.create.title": "Crear una Campaña",
  "campaigns.action": "Acción",
  "campaigns.create": "Crear Campaña",
  "campaigns.creating": "Creando…",
  "campaigns.all": "Todas las Campañas ({count})",
  "campaigns.empty": "Aún no hay Campañas.",
  "campaigns.table.label": "Campañas",
  "campaigns.table.campaign": "Campaña",
  "campaigns.table.action": "Acción",
  "campaigns.table.status": "Estado",
  "campaigns.table.run": "Ejecución",
  "campaigns.table.created": "Creada",
  "campaigns.table.control": "Control",
  "campaigns.authorize": "Autorizar fixture R0",
  "campaigns.queueRun": "Encolar Ejecución",
  "campaigns.runStatus": "ejecución {status}",
  "campaigns.candidates.title": "Candidatos y puertas de calidad ({count})",
  "campaigns.candidates.description":
    "Las decisiones de Gate son propiedad de Core y solo aparecen cuando existen recibos del verificador y del revisor. Sin Gate significa que el candidato sigue pendiente.",
  "campaigns.candidates.empty": "No hay candidatos registrados.",
  "campaigns.table.candidate": "Candidato",
  "campaigns.table.commit": "Commit",
  "campaigns.table.attempt": "Intento",
  "campaigns.table.implementer": "Implementador",
  "campaigns.table.gate": "Gate",
  "campaigns.table.reasons": "Motivos",
  "campaigns.table.recorded": "Registrado",

  "cancelCampaign.button": "Cancelar Campaña",
  "cancelCampaign.aria": "Confirmar la cancelación de la Campaña {id}",
  "cancelCampaign.confirm":
    "¿Cancelar {id}? Core solicitará la cancelación, marcará el trabajo en cola como cancelado y señalará las sesiones de proveedor activas. La terminación del proveedor externo puede quedar sin confirmar.",
  "cancelCampaign.reason": "Motivo (opcional)",
  "cancelCampaign.error": "No se pudo cancelar la Campaña.",
  "cancelCampaign.confirmButton": "Confirmar cancelación",
  "cancelCampaign.cancelling": "Cancelando…",
  "cancelCampaign.keep": "Mantener Campaña",

  "common.none": "ninguno",
  "lead.title": "Lead",
  "lead.description.start":
    "Lead es una proyección del estado propiedad de Core. La evaluación es MODEL cuando Core tiene una pasarela de modelo autorizada; el evaluador FIXTURE determinista solo está disponible cuando Core lo habilita explícitamente sin pasarela. Un plan FIXTURE se inicia con su autorización determinista. Un plan MODEL requiere una autorización explícita",
  "lead.description.end": "aquí antes de que Core cree una Campaña.",
  "lead.error.load": "No se pudieron cargar los datos de Lead.",
  "lead.error.selectProject": "Selecciona un Proyecto.",
  "lead.error.submit": "No se pudo enviar la solicitud de Lead.",
  "lead.error.assess": "No se pudo evaluar.",
  "lead.error.freeze": "No se pudo congelar.",
  "lead.error.view": "No se pudo cargar la solicitud de Lead.",
  "lead.error.start": "No se pudo iniciar el Lead.",
  "lead.error.proposalUnavailable":
    "La propuesta congelada no está disponible.",
  "lead.error.pathsEmpty": "Las rutas autorizadas no deben estar vacías.",
  "lead.error.authorizationIncomplete":
    "La autorización explícita está incompleta.",
  "lead.notice.submitted": "Solicitud de Lead {id} enviada.",
  "lead.notice.assessed": "Evaluación determinista del fixture registrada.",
  "lead.notice.frozen":
    "Plan congelado y marcado como listo. El inicio sigue siendo una acción explícita.",
  "lead.notice.started": "Campaña {id} iniciada ({status}).",
  "lead.form.title": "Enviar una solicitud de Lead",
  "lead.form.project": "Proyecto",
  "lead.form.selectProject": "Selecciona un Proyecto",
  "lead.form.action": "Acción congelada",
  "lead.form.selectAction": "Selecciona una Acción",
  "lead.form.delegation": "Delegación activa",
  "lead.form.selectDelegation": "Selecciona una delegación",
  "lead.form.objective": "Objetivo",
  "lead.form.objectivePlaceholder": "Describe el resultado previsto",
  "lead.form.submit": "Enviar solicitud de Lead",
  "lead.form.submitting": "Enviando…",
  "lead.list.title": "Solicitudes de Lead ({count})",
  "lead.list.empty": "No hay solicitudes de Lead.",
  "lead.table.id": "ID",
  "lead.table.state": "Estado",
  "lead.table.assessment": "Evaluación",
  "lead.table.objective": "Objetivo",
  "lead.table.campaign": "Campaña",
  "lead.table.updated": "Actualizada",
  "lead.table.actions": "Acciones",
  "lead.view": "Ver",
  "lead.assess": "Evaluar",
  "lead.assessHint":
    "Core selecciona MODEL cuando hay una pasarela de modelo configurada; de lo contrario solo se usa un evaluador FIXTURE determinista habilitado explícitamente.",
  "lead.freezePlan": "Congelar plan",
  "lead.startCampaign": "Iniciar Campaña",
  "lead.authorizeStart": "Autorizar inicio…",
  "lead.selected.title": "Solicitud seleccionada",
  "lead.selected.stateLabel": "Estado:",
  "lead.selected.meta": "Creada {created} · Actualizada {updated}",
  "lead.openCampaign": "Abrir Campaña {id}",
  "lead.fact.request": "Solicitud",
  "lead.fact.project": "Proyecto",
  "lead.fact.action": "Acción",
  "lead.fact.delegation": "Delegación",
  "lead.fact.configHash": "Hash de configuración",
  "lead.assessment.title": "Evaluación",
  "lead.assessment.meta": "Mecanismo {mechanism} · registrada {date} · esquema",
  "lead.assessment.modelWarning":
    "Evaluación MODEL. El inicio requiere una autorización explícita",
  "lead.assessment.modelWarningEnd":
    "que coincida con la ruta, la delegación, las rutas permitidas y los presupuestos congelados.",
  "lead.assessment.fixtureNote":
    "Evaluación determinista del fixture. No es evidencia de calidad del modelo ni semántica.",
  "lead.assessment.effort": "Esfuerzo",
  "lead.assessment.evidenceRefs": "Referencias de evidencia",
  "lead.assessment.changeImpact": "Impacto del cambio",
  "lead.assessment.validationNeeds": "Necesidades de validación",
  "lead.assessment.knowledgeGaps": "Lagunas de conocimiento",
  "lead.assessment.assumptions": "Supuestos",
  "lead.assessment.uncertainty": "Incertidumbre",
  "lead.assessment.suggestedNextAction": "Siguiente acción sugerida",
  "lead.assessment.decodeError":
    "No se pudo decodificar el JSON de evaluación registrado.",
  "lead.assessment.none": "No hay evaluación registrada.",
  "lead.modelCalls.title": "Procedencia de las llamadas de modelo de Lead",
  "lead.modelCalls.none":
    "No hay ninguna llamada de modelo de Lead registrada.",
  "lead.modelCalls.providerModel": "Proveedor / modelo",
  "lead.modelCalls.reservation": "Reserva",
  "lead.modelCalls.state": "Estado",
  "lead.modelCalls.usage": "Uso",
  "lead.modelCalls.purpose": "Propósito",
  "lead.modelCalls.recorded": "Registrada",
  "lead.proposal.title": "Propuesta",
  "lead.proposal.metaLabel": "Propuesta",
  "lead.proposal.metaHash": "hash",
  "lead.proposal.metaRecorded": "registrada {date}",
  "lead.proposal.classRisk": "Clase / riesgo",
  "lead.proposal.qualityProfile": "Perfil de calidad",
  "lead.proposal.route": "Ruta",
  "lead.proposal.baseRevision": "Revisión base",
  "lead.proposal.parallel": "Paralelismo / tiempo real",
  "lead.proposal.parallelValue":
    "{parallel} en paralelo · {wallClock}s de tiempo real",
  "lead.proposal.assumptions": "Supuestos",
  "lead.proposal.risks": "Riesgos",
  "lead.proposal.workUnits": "Unidades de trabajo ({count})",
  "lead.proposal.table.index": "#",
  "lead.proposal.table.unit": "Unidad",
  "lead.proposal.table.kind": "Tipo",
  "lead.proposal.table.dependsOn": "Depende de",
  "lead.proposal.table.paths": "Rutas",
  "lead.proposal.table.checks": "Comprobaciones",
  "lead.proposal.capabilities": "capacidades",
  "lead.proposal.decodeError":
    "No se pudo decodificar el JSON de propuesta registrado.",
  "lead.proposal.none": "No hay propuesta registrada.",
  "lead.plan.title": "Plan congelado",
  "lead.plan.plan": "Plan",
  "lead.plan.planHash": "Hash del plan",
  "lead.plan.configHash": "Hash de configuración",
  "lead.plan.delegationHash": "Hash de delegación",
  "lead.plan.proposal": "Propuesta",
  "lead.plan.frozen": "Congelado",
  "lead.plan.none": "No hay plan congelado registrado.",
  "lead.start.title": "Iniciar Campaña",
  "lead.start.policyNote":
    "Core también debe tener activada su política de inicio autónomo; de lo contrario se rechaza el inicio sin crear filas de Campaña.",
  "lead.start.fixtureNote":
    "El plan congelado tiene una evaluación FIXTURE determinista. Core registra la autorización FIXTURE predeterminada; no se usa ninguna ruta de proveedor ni llamada de modelo.",
  "lead.start.starting": "Iniciando…",
  "lead.start.modelWarning":
    "Se requiere una autorización explícita TRUSTED_LOCAL_PROVIDER. Core rechaza una autorización ausente, no coincidente o más amplia antes de crear cualquier fila de Campaña.",
  "lead.start.authorizationId": "ID de autorización",
  "lead.start.actor": "Actor",
  "lead.start.rationale": "Justificación",
  "lead.start.paths": "Rutas autorizadas (separadas por comas)",
  "lead.start.routeNote": "Ruta {route} · Delegación {delegation} · Riesgo R0",
  "lead.start.risk": "Riesgo",
  "lead.start.technicalLimits":
    "Core aplica límites técnicos de operación V2 y supervisión determinista del progreso. No son topes de turnos, intentos, sesiones, tokens, coste ni fecha límite de Campaña; la envolvente de la solicitud sigue siendo autoritativa para el gasto.",
  "lead.start.tools": "Herramientas permitidas (separadas por comas)",
  "lead.start.authorize": "Autorizar e iniciar Campaña",
  "lead.start.authorizing": "Autorizando…",
  "lead.start.loading": "Cargando los campos de autorización…",
  "lead.start.mechanismUnavailable":
    "El mecanismo de evaluación no está disponible; el inicio está bloqueado.",
  "lead.rawAssessment": "JSON de evaluación sin procesar",
  "lead.rawProposal": "JSON de propuesta sin procesar",
  "lead.footnote":
    "El inicio es una operación explícita de Core. Un plan MODEL requiere la autorización proporcionada por el operador arriba; el modelo nunca se inicia ni se autoriza a sí mismo. La ampliación de presupuesto, la entrega y las decisiones de calidad quedan fuera de esta vista.",

  "agentOffice.title": "Oficina de agentes",
  "agentOffice.description":
    "Participantes de ingeniería registrados, proyectados desde sesiones de Core, solicitudes de Lead, recibos independientes y registros de Trabajadores. Sin movimiento, razonamiento ni actividad de herramientas simulados.",
  "agentOffice.meta.participantsOne": "{count} participante en esta proyección",
  "agentOffice.meta.participantsOther":
    "{count} participantes en esta proyección",
  "agentOffice.meta.currentOne": "{count} observación actual",
  "agentOffice.meta.currentOther": "{count} observaciones actuales",
  "agentOffice.meta.stale": "{count} sin resolver y obsoletas",
  "agentOffice.meta.snapshot": "Instantánea {date}",
  "agentOffice.error.load":
    "No se pudo cargar la proyección de la Oficina de agentes.",
  "agentOffice.error.refresh": "Falló la actualización de Core.",
  "agentOffice.loading": "Cargando la Oficina de agentes…",

  "agentOffice.error.refreshBody":
    "Se muestra la última instantánea autoritativa{from}. Una vista desconectada no significa que un participante se haya detenido.",
  "agentOffice.error.from": " de {date}",
  "agentOffice.page.more":
    "Se muestran los primeros {count} participantes. La proyección está acotada; refina los filtros de Campaña, rol, proveedor o estado para inspeccionar más. No se ocultó ningún registro en silencio.",
  "agentOffice.stale.one":
    "{count} observación de participante sin resolver está obsoleta.",
  "agentOffice.stale.other":
    "{count} observaciones de participantes sin resolver están obsoletas.",
  "agentOffice.stale.body":
    "La sesión registrada no tiene un lease activo coincidente. Revisa la limpieza; esto no prueba que la sesión externa se haya detenido.",
  "agentOffice.filters.role": "Rol",
  "agentOffice.filters.allRoles": "Todos los roles",
  "agentOffice.filters.status": "Estado registrado",
  "agentOffice.filters.allStatuses": "Todos los estados",
  "agentOffice.filters.provider": "Proveedor",
  "agentOffice.filters.allProviders": "Todos los proveedores",
  "agentOffice.filters.campaign": "Campaña",
  "agentOffice.filters.allCampaigns": "Todas las Campañas",
  "agentOffice.filters.untitledCampaign": "Campaña {id}",
  "agentOffice.filters.project": "Proyecto",
  "agentOffice.filters.allProjects": "Todos los Proyectos",
  "agentOffice.filters.projectHelp":
    "Solo alcance de la proyección. La autorización del operador sigue siendo global para la Factory.",
  "agentOffice.filters.clear": "Limpiar filtros",
  "agentOffice.filters.note":
    "Core aplica los filtros a la proyección de participantes. No conceden ni restringen la autoridad del operador.",
  "agentOffice.participants.title": "Participantes",
  "agentOffice.participants.meta":
    "{count} mostrados · ordenados por la última observación registrada",
  "agentOffice.views.label": "Vistas de la Oficina de agentes",
  "agentOffice.views.floor": "Oficina visual",
  "agentOffice.views.table": "Tabla",
  "agentOffice.views.timeline": "Cronología",
  "agentOffice.emptyFilteredTitle": "No hay participantes coincidentes",
  "agentOffice.emptyFilteredDescription":
    "Ningún registro autoritativo de participante coincide con los filtros actuales. Limpia un filtro o inspecciona otra Campaña.",
  "agentOffice.emptyTitle": "No hay participantes registrados",
  "agentOffice.emptyDescription":
    "Core aún no tiene ningún participante registrado de Lead, Implementador, Verificador, Revisor o Trabajador. Inicia una Campaña autorizada para poblar la Oficina.",
  "agentOffice.openCampaigns": "Abrir Campañas",
  "agentOffice.sources.summary":
    "Fuentes de la proyección y niveles de evidencia",
  "agentOffice.sources.note":
    "Los eventos de herramientas del proveedor se leen del libro",
  "agentOffice.sources.noteEnd":
    "existente mediante una proyección acotada y redactada de Core. El sondeo de Office no es un flujo de eventos.",
  "agentOffice.participantMissingTitle": "Participante no encontrado",
  "agentOffice.participantMissingDescription":
    "La identidad del participante solicitado no está en la proyección actual de Core. Puede estar filtrada por el alcance de la Campaña o ya no estar registrada.",
  "agentOffice.legend.title": "Estado veraz",
  "agentOffice.legend.current":
    "Core tiene una generación de lease activa coincidente.",
  "agentOffice.legend.stale":
    "La sesión no está resuelta, pero ningún lease activo coincide con ella.",
  "agentOffice.legend.final": "El ciclo de vida registrado es terminal.",
  "agentOffice.legend.notExposed": "Core no registra el hecho solicitado.",
  "agentOffice.role.IMPLEMENTER": "Implementador",
  "agentOffice.role.LEAD": "Lead",
  "agentOffice.role.VERIFIER": "Verificador",
  "agentOffice.role.REVIEWER": "Revisor",
  "agentOffice.role.WORKER": "Trabajador",
  "agentOffice.statusGroup.providerSession": "Sesión de proveedor",
  "agentOffice.statusGroup.leadRequest": "Solicitud de Lead",
  "agentOffice.statusGroup.qualityReceipt": "Recibo de calidad",
  "agentOffice.statusGroup.worker": "Trabajador",
  "agentOffice.zone.planning": "Planificación",
  "agentOffice.zone.planningDescription":
    "Operaciones de planificación y evaluación registradas por Core. Una llamada de modelo no es un agente en ejecución continua.",
  "agentOffice.zone.implementation": "Implementación",
  "agentOffice.zone.implementationDescription":
    "Sesiones de proveedor observadas, vinculadas a un Intento y a una generación de lease.",
  "agentOffice.zone.verification": "Verificación",
  "agentOffice.zone.verificationDescription":
    "Recibos de verificación independiente registrados por Core.",
  "agentOffice.zone.review": "Revisión",
  "agentOffice.zone.reviewDescription":
    "Recibos de revisión independiente registrados por Core, incluidos el mecanismo y la procedencia.",
  "agentOffice.zone.operations": "Operaciones",
  "agentOffice.zone.operationsDescription":
    "Identidad de registro del Trabajador. Core no expone la actividad del heartbeat en esta proyección.",
  "agentOffice.zone.recorded": "{count} registrados",
  "agentOffice.scene.label": "Planta isométrica de la Oficina",
  "agentOffice.scene.emptyStations": "Puestos sin un participante registrado:",
  "agentOffice.scene.hint":
    "Estudio isométrico determinista de la misma proyección de participantes de Core. Arrastra para desplazar; usa la rueda o los controles para ampliar. Pasa el cursor o selecciona un avatar para ver su identidad y observación registradas; al seleccionarlo se abre el inspector. La posición del puesto es determinista para este conjunto observado; no se simula movimiento ni actividad.",
  "agentOffice.scene.pan": "Desplazar la planta de la Oficina",
  "agentOffice.scene.panLeft": "Desplazar a la izquierda",
  "agentOffice.scene.panRight": "Desplazar a la derecha",
  "agentOffice.scene.panUp": "Desplazar hacia arriba",
  "agentOffice.scene.panDown": "Desplazar hacia abajo",
  "agentOffice.scene.zoom": "Ampliar la planta de la Oficina",
  "agentOffice.scene.zoomIn": "Ampliar",
  "agentOffice.scene.zoomOut": "Reducir",
  "agentOffice.scene.zoomValue": "Zoom {percent}%",
  "agentOffice.scene.fit": "Ajustar escena",
  "agentOffice.inspector.hide": "Ocultar inspector",
  "agentOffice.inspector.show": "Mostrar inspector",
  "agentOffice.scene.duplicatesOne":
    "Se ignoró una identidad de participante duplicada; la planta muestra un avatar por identidad registrada.",
  "agentOffice.scene.duplicatesOther":
    "Se ignoraron {count} identidades de participante duplicadas; la planta muestra un avatar por identidad registrada.",
  "agentOffice.route.notExposed": "Ruta no expuesta",
  "agentOffice.route.requested": "solicitada",
  "agentOffice.route.observed": "observada",
  "agentOffice.assignment.unitCampaign": "Unidad {unit} · Campaña {campaign}",
  "agentOffice.assignment.campaign": "Campaña {id}",
  "agentOffice.assignment.leadRequest": "Solicitud de Lead {id}",
  "agentOffice.assignment.none": "No hay asignación de Campaña registrada",
  "agentOffice.card.inspect":
    "Inspeccionar {role} {id}, estado {status}, observación {observation}",
  "agentOffice.table.label": "Participantes de la Oficina de agentes",
  "agentOffice.table.roleParticipant": "Rol / participante",
  "agentOffice.table.status": "Estado",
  "agentOffice.table.observation": "Observación",
  "agentOffice.table.route": "Ruta",
  "agentOffice.table.assignment": "Asignación",
  "agentOffice.table.session": "Sesión",
  "agentOffice.table.lastObserved": "Última observación",
  "agentOffice.table.generation": "generación {generation}",
  "agentOffice.table.noSession": "No se aplica ninguna sesión",
  "agentOffice.emptyTableTitle": "No hay participantes",
  "agentOffice.emptyTableDescription":
    "Ningún participante coincide con los filtros autoritativos actuales.",
  "agentOffice.emptyTimelineTitle": "No hay observaciones de participantes",
  "agentOffice.emptyTimelineDescription":
    "Ningún participante coincide con los filtros autoritativos actuales.",
  "agentOffice.timeline.note":
    "Esta vista ordena los mismos registros de participantes por su última observación registrada. No es un flujo de eventos y no inventa actividad entre observaciones.",
  "agentOffice.timeline.recorded": "Registrado {date} · fuente {source}",
  "inspector.title": "Inspector de participantes",
  "inspector.close": "Cerrar el inspector de participantes",
  "inspector.assignment": "Asignación e identidad",
  "inspector.route": "Ruta del proveedor",
  "inspector.session": "Sesión de proveedor",
  "inspector.usage": "Uso",
  "inspector.evidence": "Evidencia de calidad",
  "inspector.error": "Error y limpieza",
  "inspector.timestamps": "Marcas de tiempo registradas",
  "inspector.selectTitle": "Selecciona un participante",
  "inspector.selectDescription":
    "Elige una estación de trabajo, una fila de la tabla o una entrada de la cronología para inspeccionar sus registros autoritativos de Core.",
  "inspector.participant": "Participante",
  "inspector.principal": "Principal",
  "inspector.project": "Proyecto",
  "inspector.action": "Acción",
  "inspector.campaign": "Campaña",
  "inspector.workUnit": "Unidad de trabajo",
  "inspector.run": "Ejecución",
  "inspector.attempt": "Intento",
  "inspector.attemptGeneration": "Generación del intento",
  "inspector.worker": "Trabajador",
  "inspector.leadRequest": "Solicitud de Lead",
  "inspector.modelCalls": "Llamadas de modelo",
  "inspector.modelCallsRecorded": "{count} registradas",
  "inspector.modelCallsLatest": "última {state}",
  "inspector.provenance": "Procedencia: {value}",
  "inspector.externalSession": "Sesión externa",
  "inspector.created": "Creada",
  "inspector.updated": "Actualizada",
  "inspector.input": "Entrada",
  "inspector.output": "Salida",
  "inspector.totalTokens": "Tokens totales",
  "inspector.measuredCost": "Coste medido",
  "inspector.usageUnknown":
    "Core registra este uso como desconocido, no como cero.",
  "inspector.noUsage":
    "No se aplica ningún uso a este registro de participante.",
  "inspector.candidate": "Candidato",
  "inspector.commit": "Commit",
  "inspector.tree": "Árbol",
  "inspector.gate": "Quality Gate",
  "inspector.verifierReceipt": "Recibo del verificador",
  "inspector.reviewerReceipt": "Recibo del revisor",
  "inspector.openWorkGraph": "Abrir WorkGraph",
  "inspector.openExecution": "Abrir ejecución",
  "inspector.openEvidence": "Abrir evidencia",
  "inspector.noGateRecorded": "SIN GATE REGISTRADO",
  "inspector.noEvidence":
    "No hay ningún candidato ni evidencia de calidad vinculados a este registro de participante.",
  "inspector.cleanup": "Limpieza: {cleanup}",
  "inspector.recorded": "Registrado",
  "inspector.lastObserved": "Última observación",
  "inspector.routeText": "solicitada {requested} · observada {observed}",
  "inspector.detail.recorded": "registrado",
  "inspector.detail.withheld": "contenido del proveedor retenido",
  "inspector.detail.redacted": "registro heredado redactado",
  "inspector.detail.empty": "sin detalle registrado",
  "inspector.toolEvents.title": "Eventos de herramientas registrados",
  "inspector.toolEvents.refresh": "Actualizar eventos",
  "inspector.toolEvents.description":
    "Proyección de solo lectura de provider_tool_events. El detalle libre del proveedor se retiene salvo que Core lo clasifique como seguro.",
  "inspector.toolEvents.loading":
    "Cargando eventos de herramientas registrados…",
  "inspector.toolEvents.emptyTitle":
    "No hay eventos de herramientas registrados",
  "inspector.toolEvents.emptyDescription":
    "Core no tiene ningún evento de herramienta del proveedor para esta sesión exacta. Una lista vacía no es evidencia de inactividad.",
  "inspector.toolEvents.discardedOne":
    "Core descartó {count} registro malformado o fuera de orden.",
  "inspector.toolEvents.discardedOther":
    "Core descartó {count} registros malformados o fuera de orden.",
  "inspector.toolEvents.loadMore": "Cargar más eventos",
  "inspector.toolEvents.loadingMore": "Cargando…",
  "inspector.toolEvents.end": "Fin de la proyección de eventos registrados.",
  "inspector.toolEvents.error":
    "No se pudieron cargar los eventos de herramientas registrados.",
  "inspector.toolEvents.errorMore":
    "No se pudieron cargar más eventos de herramientas.",
  "inspector.toolEvents.table.label": "Eventos de herramientas registrados",
  "inspector.toolEvents.table.seq": "Sec.",
  "inspector.toolEvents.table.recorded": "Registrado",
  "inspector.toolEvents.table.tool": "Herramienta",
  "inspector.toolEvents.table.decision": "Decisión",
  "inspector.toolEvents.table.detail": "Detalle",
  "inspector.toolEvents.table.callRef": "Ref. de llamada",
  "inspector.toolEvents.digest": "resumen {id}",

  "issues.title": "Incidencias",
  "issues.description":
    "Instantáneas sincronizadas de incidencias de GitHub para un Proyecto vinculado. El texto de la incidencia no es de confianza y se muestra como texto plano; Core nunca lo trata como instrucciones.",
  "issues.meta.snapshots": "Instantáneas propiedad de Core",
  "issues.descriptionSimplified":
    "Incidencias de GitHub en un solo tablero. La sincronización es automática y puedes iniciar una solicitud gobernada desde cualquier incidencia lista.",
  "issues.loading": "Cargando incidencias de GitHub…",
  "issues.emptyTitle": "Aún no hay incidencias de GitHub",
  "issues.emptyDescription":
    "Conecta GitHub y vincula un repositorio a un Proyecto; las incidencias aparecerán aquí automáticamente.",
  "issues.openProjects": "Abrir Proyectos",
  "issues.newRequest": "Nueva solicitud",
  "issues.filter.project": "Proyecto",
  "issues.filter.allProjects": "Todos los Proyectos",
  "issues.board.label": "Tablero de flujo de incidencias",
  "issues.board.ready": "Listas",
  "issues.board.queued": "En cola",
  "issues.board.working": "En curso",
  "issues.board.review": "En revisión",
  "issues.board.attention": "Requieren atención",
  "issues.board.done": "Terminadas",
  "issues.board.empty": "Nada por aquí.",
  "issues.board.policyDisabled":
    "La admisión automática está desactivada para este Proyecto.",
  "issues.board.requestFailed":
    "La solicitud vinculada falló. Ábrela para ver la causa registrada.",
  "issues.board.requestBlocked":
    "La solicitud vinculada está bloqueada. Ábrela para ver la causa registrada.",
  "issues.board.requestCancelled":
    "La solicitud vinculada fue cancelada; inicia una nueva si la incidencia sigue siendo relevante.",
  "issues.board.requestUnknown":
    "Se creó una solicitud para esta incidencia; su estado actual está fuera de la página cargada. Abre la solicitud para ver el estado autoritativo.",
  "issues.board.partialTitle": "Algunos Proyectos no se pudieron cargar",
  "issues.board.partialHelp":
    "El tablero está incompleto para estos Proyectos. Reintenta cuando Core o GitHub estén disponibles.",
  "issues.board.truncated":
    "El tablero muestra las primeras 100 incidencias por Proyecto ({count} conocidas). Filtra por Proyecto o abre GitHub para ver el resto.",
  "issues.start.action": "Iniciar trabajo",
  "issues.start.starting": "Iniciando…",
  "issues.start.reason": "Iniciar trabajo desde la incidencia #{number}",
  "issues.start.error": "No se pudo iniciar el trabajo.",
  "issues.start.blocked": "Core bloqueó esta incidencia: {reasons}",
  "issues.start.pending": "La solicitud quedó en cola, pero aún no se creó.",
  "issues.detail.github": "Abrir en GitHub",
  "issues.detail.openRequest": "Abrir solicitud",
  "issues.setup.action": "Configurar admisión automática",
  "issues.setup.title": "Admisión automática de incidencias",
  "issues.setup.description":
    "Elige qué incidencias pueden convertirse en solicitudes de trabajo. Nada se ejecuta hasta que apruebes un plan.",
  "issues.setup.acknowledge":
    "Autorizo esta política acotada de admisión para el Proyecto, perfil, etiquetas y caducidad exactos mostrados.",
  "issues.setup.save": "Guardar política",
  "issues.setup.saving": "Guardando…",
  "issues.github.setup": "Configurar GitHub",
  "issues.github.title": "Conexión con GitHub",
  "issues.github.connected": "Conectado",
  "issues.github.disconnected": "Sin conexión",
  "issues.github.token": "Token de GitHub",
  "issues.github.tokenHelp": "Core cifra el token y Office nunca lo almacena.",
  "issues.github.connect": "Conectar GitHub",
  "issues.github.connecting": "Conectando…",
  "issues.github.connectedAs": "Conectado como {login}.",
  "issues.github.loadRepositories": "Cargar repositorios",
  "issues.github.project": "Proyecto",
  "issues.github.selectProject": "Selecciona un Proyecto",
  "issues.github.repository": "Repositorio",
  "issues.github.loadingRepositories": "Cargando repositorios…",
  "issues.github.selectRepository": "Selecciona un repositorio",
  "issues.github.bind": "Vincular repositorio",
  "issues.github.binding": "Vinculando…",
  "issues.intake.defaultReason":
    "Habilitar la admisión automática de incidencias",
  "issues.meta.manual": "Sincronización manual",
  "issues.meta.noExecution": "Sin ejecución de agentes",
  "issues.refresh": "Actualizar",
  "issues.refreshAction": "Actualizar incidencias",
  "issues.refreshing": "Actualizando…",
  "issues.refresh.done": "Incidencias sincronizadas desde GitHub.",
  "issues.sync": "Sincronizar incidencias",
  "issues.syncing": "Sincronizando…",
  "issues.syncBackoffTitle": "Espera por límite de tasa de GitHub hasta {date}",
  "issues.syncBindFirst": "Vincula primero un repositorio de GitHub",
  "issues.syncConnectFirst": "Conecta GitHub primero",
  "issues.error.integrationUnavailable": "Integración con GitHub no disponible",
  "issues.error.loadState":
    "No se pudo cargar el estado de la integración con GitHub.",
  "issues.error.issueNumber": "El número de incidencia no es válido.",
  "issues.error.issueGone":
    "La incidencia ya no está en la instantánea sincronizada.",
  "issues.error.detail": "No se pudo cargar el detalle de la incidencia.",
  "issues.error.snapshot":
    "No se pudo cargar la instantánea sincronizada de incidencias.",
  "issues.error.connect": "No se pudo verificar la credencial de GitHub.",
  "issues.error.disconnect": "No se pudo desconectar GitHub.",
  "issues.error.repositories":
    "No se pudieron cargar los repositorios de GitHub.",
  "issues.error.bind": "No se pudo vincular el repositorio de GitHub.",
  "issues.error.sync": "No se pudo sincronizar las incidencias de GitHub.",
  "issues.notice.connected":
    "Credencial de GitHub verificada para {login}. No se implica acceso a repositorios ni inferencia.",
  "issues.notice.disconnected":
    "Conexión de GitHub revocada. La credencial cifrada se borró y la sincronización está deshabilitada.",
  "issues.notice.rateLimited":
    "Se alcanzó el límite de tasa de GitHub. Reintenta después de {date}.",
  "issues.notice.noRepositories":
    "GitHub no devolvió repositorios visibles para esta credencial.",
  "issues.notice.bound":
    "Se vinculó {repo} en la rama {branch}. Ejecuta una sincronización para importar las incidencias.",
  "issues.notice.syncCompleted":
    "Sincronización completada: {fetched} obtenidas, {created} creadas, {updated} actualizadas, {removed} eliminadas.",
  "issues.notice.syncStatus": "La sincronización terminó con {status}.",
  "issues.connection.title": "Conexión con GitHub",
  "issues.connection.loading": "Cargando la conexión con GitHub…",
  "issues.connection.detailFallback":
    "Core guarda el token de GitHub cifrado y nunca lo devuelve a Office.",
  "issues.connection.login": "Inicio de sesión autenticado",
  "issues.connection.scopes": "Alcances del token",
  "issues.connection.noneReported": "ninguno informado",
  "issues.connection.scopesUnreported": "no informado por este tipo de token",
  "issues.connection.verifiedAt": "Verificado el",
  "issues.connection.fingerprint": "Huella de la credencial",
  "issues.connection.revision": "Revisión",
  "issues.connection.note":
    "Un token verificado solo demuestra autenticación. No demuestra acceso a repositorios, inferencia, cuota ni autoridad de entrega.",
  "issues.connection.replace": "Sustituir token",
  "issues.connection.token": "Token de GitHub",
  "issues.connection.replaceHelp":
    "Core lo guarda cifrado. Nunca se escribe en el almacenamiento del navegador ni lo devuelve Core.",
  "issues.connection.connectHelp":
    "Usa un token de grano fino o clásico con acceso de lectura a las Incidencias del repositorio. Core lo verifica con GitHub, lo guarda cifrado y nunca lo devuelve.",
  "issues.connection.verifying": "Verificando…",
  "issues.connection.verify": "Verificar y guardar",
  "issues.connection.disconnectLegend": "Confirmar la desconexión de GitHub",
  "issues.connection.disconnectDescription":
    "Desconectar borra la credencial cifrada, deshabilita la conexión y detiene toda sincronización.",
  "issues.connection.disconnecting": "Desconectando…",
  "issues.connection.confirmDisconnect": "Confirmar desconexión",
  "issues.connection.disconnect": "Desconectar GitHub",
  "issues.connection.cancel": "Cancelar",
  "issues.connection.audit": "Auditoría de la conexión ({count})",
  "issues.connection.auditEntry": "revisión {revision} por {actor} — {date}",
  "issues.project.title": "Proyecto y repositorio",
  "issues.project.loading": "Cargando Proyectos…",
  "issues.project.noneTitle": "No hay Proyectos registrados",
  "issues.project.noneDescription":
    "Registra un Proyecto antes de vincular un repositorio de GitHub.",
  "issues.project.label": "Proyecto",
  "issues.project.select": "Selecciona un Proyecto",
  "issues.repository.name": "Repositorio",
  "issues.repository.branch": "Rama predeterminada",
  "issues.repository.boundAt": "Vinculado el",
  "issues.repository.unbound":
    "Este Proyecto no tiene ningún repositorio de GitHub vinculado. Vincular no importa incidencias hasta que se ejecute una sincronización.",
  "issues.repository.change": "Cambiar vinculación",
  "issues.repository.browse": "Explorar repositorios de GitHub",
  "issues.repository.browsing": "Cargando repositorios…",
  "issues.repository.visible": "Repositorio visible",
  "issues.repository.visiblePlaceholder": "Selecciona un repositorio…",
  "issues.repository.visibleHelp":
    "Los repositorios privados solo se muestran cuando el token puede acceder a ellos.",
  "issues.repository.private": " (privado)",
  "issues.repository.owner": "Propietario",
  "issues.repository.ownerPlaceholder": "propietario",
  "issues.repository.repoPlaceholder": "repositorio",
  "issues.repository.branchPlaceholder": "main",
  "issues.repository.binding": "Vinculando…",
  "issues.repository.bind": "Vincular repositorio",
  "issues.repository.connectFirst": "Conecta GitHub para explorar repositorios",
  "issues.list.title": "Incidencias sincronizadas",
  "issues.list.lastSync": "Última sincronización correcta {date}",
  "issues.list.neverSynced": "Nunca sincronizado",
  "issues.list.retryAfter": "Reintento por límite de tasa después de {date}",
  "issues.list.lastRun":
    "Última ejecución: {fetched} obtenidas, {created} creadas, {updated} actualizadas, {removed} eliminadas",
  "issues.list.backoffNotice":
    "La espera por límite de tasa de GitHub está activa hasta {date}. La sincronización está deshabilitada para todos los Proyectos que comparten esta credencial.",
  "issues.list.truncatedNotice":
    "Solo se sincronizan las primeras páginas acotadas de incidencias. Las incidencias adicionales de GitHub no se muestran y la reconciliación de eliminaciones está suspendida para esta instantánea.",
  "issues.list.selectProjectTitle": "Selecciona un Proyecto",
  "issues.list.selectProjectDescription":
    "Elige un Proyecto para inspeccionar su instantánea de incidencias de GitHub.",
  "issues.filters.state": "Estado",
  "issues.filters.open": "Abiertas",
  "issues.filters.closed": "Cerradas",
  "issues.filters.allStates": "Todos los estados",
  "issues.filters.label": "Etiqueta",
  "issues.filters.labelPlaceholder": "etiqueta exacta",
  "issues.filters.search": "Buscar en el título o el cuerpo",
  "issues.filters.searchPlaceholder": "texto",
  "issues.filters.apply": "Aplicar filtros",
  "issues.filters.clear": "Limpiar",
  "issues.list.loading": "Cargando incidencias sincronizadas…",
  "issues.list.unavailableTitle": "Instantánea de incidencias no disponible",
  "issues.list.unboundTitle": "No hay ningún repositorio vinculado",
  "issues.list.unboundDescription":
    "Vincula arriba un repositorio de GitHub y ejecuta una sincronización para importar sus incidencias.",
  "issues.list.emptyNeverTitle": "No se ha sincronizado ninguna incidencia",
  "issues.list.emptyNeverDescription":
    "Ejecuta Sincronizar incidencias para obtener la primera instantánea acotada de este repositorio.",
  "issues.list.emptyFilteredTitle":
    "Ninguna incidencia coincide con estos filtros",
  "issues.list.emptyFilteredDescription":
    "Ajusta el estado, la etiqueta o el filtro de búsqueda.",
  "issues.list.emptyRepoTitle": "GitHub no informó de incidencias",
  "issues.list.emptyRepoDescription":
    "La última sincronización correcta no encontró incidencias en este repositorio.",
  "issues.table.label": "Incidencias sincronizadas",
  "issues.intake.select": "Seleccionar",
  "issues.intake.selectIssue": "Seleccionar incidencia n.º {number}",
  "issues.table.number": "#",
  "issues.table.title": "Título",
  "issues.table.state": "Estado",
  "issues.table.labels": "Etiquetas",
  "issues.table.author": "Autor",
  "issues.table.updated": "Actualizada",
  "issues.pagination.showing": "Mostrando {from}–{to} de {total}",
  "issues.pagination.previous": "Anterior",
  "issues.pagination.next": "Siguiente",
  "issues.detail.title": "Detalle de la incidencia",
  "issues.start.started": "Trabajo iniciado desde la incidencia #{number}.",
  "issues.autoStart.label": "Iniciar automáticamente incidencias listas",
  "issues.autoStart.help":
    "Mientras Office esté abierto, inicia una incidencia lista a la vez. La revisión ocurre antes de implementar.",
  "issues.detail.close": "Cerrar",
  "issues.detail.loading": "Cargando la incidencia…",
  "issues.detail.unavailableTitle": "Incidencia no disponible",
  "issues.detail.author": "Autor: {author}",
  "issues.detail.updated": "Actualizada {date}",
  "issues.detail.closed": "Cerrada {date}",
  "issues.detail.comments": "{count} comentarios en GitHub (sin sincronizar)",
  "issues.detail.truncated":
    "El cuerpo almacenado se truncó en el límite de Core. Lee la incidencia completa en GitHub.",
  "issues.detail.noDescription": "No se proporcionó ninguna descripción.",
  "issues.detail.untrusted":
    "Contenido de GitHub no confiable mostrado como texto plano. No es una instrucción para los agentes de Factory y no concede autoridad.",
  "issues.detail.open": "Abrir la incidencia en GitHub",

  "issues.intake.loading": "Cargando la política de admisión de incidencias…",
  "issues.intake.unavailableTitle": "Admisión de incidencias no disponible",
  "issues.intake.title": "Admisión de incidencias gobernada",
  "issues.intake.badge.enabled": "HABILITADA",
  "issues.intake.badge.off": "DESACTIVADA",
  "issues.intake.description":
    "Desactivada por defecto. Elige el repositorio y el perfil; las etiquetas deciden qué incidencias entran. Los límites técnicos quedan en Opciones avanzadas. Nada se ejecuta hasta que apruebes un plan.",
  "issues.intake.advanced": "Opciones avanzadas",
  "issues.intake.advancedHint":
    "Autoría, rutas, capacidades, límites técnicos y caducidad. Los valores predeterminados son seguros para la mayoría de los Proyectos.",
  "issues.intake.cancel": "Cancelar",
  "issues.intake.error.load":
    "No se pudo cargar la política de admisión de incidencias.",
  "issues.intake.editPolicy": "Editar y volver a reconocer",
  "issues.intake.disable": "Deshabilitar la admisión de incidencias",
  "issues.intake.disableReason": "Motivo de deshabilitación",
  "issues.intake.disableReasonPlaceholder":
    "por qué se deshabilita la admisión de incidencias",
  "issues.intake.disabling": "Deshabilitando…",
  "issues.intake.confirmDisable": "Confirmar deshabilitación",
  "issues.intake.notice.disabled":
    "La admisión de incidencias está deshabilitada. Los lotes activos y sus delegaciones fueron revocados.",
  "issues.intake.error.disable":
    "No se pudo deshabilitar la admisión de incidencias.",
  "issues.intake.defaultDisableReason":
    "el operador deshabilitó la admisión de incidencias",

  "issues.intake.error.noBinding":
    "Vincula un repositorio de GitHub antes de habilitar la admisión de incidencias.",
  "issues.intake.error.legacyBinding":
    "Esta vinculación es anterior a la identidad inmutable del repositorio. Vuelve a vincular desde Explorar repositorios de GitHub. Las etiquetas por sí solas nunca autorizan la admisión.",
  "issues.intake.error.noConnection":
    "GitHub no está conectado. Conecta una credencial antes de habilitar la admisión de incidencias.",
  "issues.intake.error.profile":
    "Selecciona un perfil de ejecución ejecutable.",
  "issues.intake.error.acknowledgePolicy":
    "Reconoce la política exacta antes de habilitar la admisión de incidencias.",
  "issues.intake.error.repositoryIdentity":
    "La vinculación del Proyecto no tiene un ID inmutable de repositorio. Vuelve a vincular desde Explorar repositorios de GitHub.",
  "issues.intake.error.configUnavailable":
    "La configuración del Proyecto no está disponible.",
  "issues.intake.error.reason":
    "Se requiere un motivo para el registro de auditoría.",

  "issues.intake.fact.policyRevision": "Revisión de la política",
  "issues.intake.fact.repository": "Repositorio",
  "issues.intake.fact.repositoryValue": "{name} (ID {id})",
  "issues.intake.fact.requiredLabels": "Etiquetas obligatorias",
  "issues.intake.fact.excludedLabels": "Etiquetas excluidas",
  "issues.intake.fact.authorIds": "ID de autor",
  "issues.intake.fact.authorAssociation": "Asociación del autor",
  "issues.intake.fact.profile": "Perfil",
  "issues.intake.fact.profileValue": "{id} rev. {revision}",
  "issues.intake.fact.riskCeiling": "Techo de riesgo",
  "issues.intake.fact.paths": "Rutas",
  "issues.intake.fact.capabilities": "Capacidades",
  "issues.intake.fact.maxIssues": "Máx. incidencias / concurrencia",
  "issues.intake.fact.costValue": "{perIssue} / {perBatch} micros",
  "issues.intake.fact.expires": "Caduca",
  "issues.intake.fact.autoStart": "Inicio automático",
  "issues.intake.fact.autoStartValue": "no concedido por esta política",
  "issues.intake.fact.autoStartNote":
    "El inicio automático del perfil se ignora para la admisión de incidencias. Esta política solo permite la conciliación determinista en propuestas ordinarias.",

  "issues.intake.field.repository": "Repositorio vinculado",
  "issues.intake.field.repositoryHelp":
    "Repositorio vinculado; se requiere el ID inmutable del repositorio de GitHub.",
  "issues.intake.field.profile": "Perfil de ejecución",
  "issues.intake.field.profileHelp":
    "Solo se pueden reconocer revisiones exactas ejecutables.",
  "issues.intake.field.profileSelect": "Selecciona un perfil…",
  "issues.intake.field.profileOption": "{name} rev. {revision}",
  "issues.intake.field.notExecutable": " (no ejecutable)",
  "issues.intake.field.requiredLabels":
    "Etiquetas obligatorias (separadas por comas)",
  "issues.intake.field.requiredLabelsHelp":
    "Todas las etiquetas indicadas deben estar presentes. Las etiquetas por sí solas nunca autorizan nada.",
  "issues.intake.field.excludedLabels": "Etiquetas excluidas",
  "issues.intake.field.authorIds":
    "ID de autor (ID inmutables de usuario de GitHub)",
  "issues.intake.field.authorIdsHelp":
    "Los nombres de usuario no son identidad. Los ID de autor desconocidos fallan de forma cerrada.",
  "issues.intake.field.associations": "Asociaciones permitidas",
  "issues.intake.field.paths": "Rutas permitidas (separadas por comas)",
  "issues.intake.field.pathsHelp":
    "Deben estar dentro de la configuración del Proyecto. Se rechazan las rutas protegidas de política, entrega, credenciales y migraciones.",
  "issues.intake.field.capabilities": "Capacidades",
  "issues.intake.field.capabilitiesHelp":
    "Capacidades en kebab-case ya presentes en la configuración del Proyecto.",
  "issues.intake.field.maxIssues": "Máx. incidencias por lote",
  "issues.intake.field.policyExpiry": "Caducidad de la política",
  "issues.intake.field.reason": "Motivo del reconocimiento",
  "issues.intake.field.reasonHelp":
    "Se guarda en la auditoría inmutable. No incluyas secretos ni cuerpos de incidencias.",
  "issues.intake.field.acknowledge":
    "Reconozco esta política exacta de repositorio, autoría, etiquetas, perfil, rutas, R0 y presupuesto. Esto no inicia ninguna Campaña.",
  "issues.intake.acknowledging": "Reconociendo…",
  "issues.intake.saveRevision": "Guardar nueva revisión de la política",
  "issues.intake.enable": "Habilitar la admisión de incidencias",
  "issues.intake.notice.policySaved":
    "Revisión de la política de admisión reconocida. La ejecución sigue deshabilitada; cada lote y propuesta siguen siendo explícitos.",
  "issues.intake.error.savePolicy":
    "No se pudo guardar la política de admisión de incidencias.",
  "issues.intake.notice.autoStart":
    "Este perfil tiene el inicio automático habilitado. La admisión de incidencias lo ignora: siguen siendo necesarios una política, un lote y una aprobación explícita, y este panel no permite iniciar una Campaña de forma autónoma.",

  "issues.intake.selection.title": "Selección exacta de instantáneas",
  "issues.intake.selection.empty":
    "Selecciona incidencias con las casillas de la tabla de incidencias sincronizadas. La selección es solo manual; no hay suscripción a incidencias futuras.",
  "issues.intake.selection.selected":
    "{count} instantánea(s) seleccionada(s). Coste máximo reconocido: {cost} micros.",
  "issues.intake.selection.badge": "{count} SELECCIONADAS",
  "issues.intake.field.batchBudgetHelp":
    "Debe cubrir {count} instantánea(s) seleccionada(s): al menos {minimum} micros.",
  "issues.intake.field.batchExpiry": "Caducidad del lote",
  "issues.intake.field.batchReason": "Motivo del lote",
  "issues.intake.field.batchReasonHelp":
    "Ningún cuerpo de incidencia se copia en la auditoría ni en la telemetría.",
  "issues.intake.field.batchAcknowledge":
    "Reconozco estos ID de incidencia y resúmenes de contenido exactos. Una edición posterior o una incidencia nueva requiere un nuevo reconocimiento.",
  "issues.intake.acknowledgingBatch": "Reconociendo el lote…",
  "issues.intake.acknowledgeBatch": "Reconocer lote finito",
  "issues.intake.error.noSelection":
    "Selecciona al menos una instantánea exacta de incidencia.",
  "issues.intake.error.acknowledgeBatch":
    "Reconoce las instantáneas exactas seleccionadas antes de crear un lote.",
  "issues.intake.error.batchReason":
    "Se requiere un motivo para el reconocimiento del lote.",
  "issues.intake.error.batchBudget":
    "El presupuesto del lote debe cubrir las instantáneas seleccionadas (mínimo {minimum} micros).",
  "issues.intake.notice.batchCreated":
    "Reconocimiento registrado: {count} instantánea(s) exacta(s). La conciliación sigue requiriendo una acción independiente del operador y nunca inicia una Campaña.",
  "issues.intake.error.batch": "Falló el reconocimiento del lote.",
  "issues.intake.error.withCode": "{message} ({code})",

  "issues.intake.batches.title": "Lotes y cola duradera",
  "issues.intake.batches.emptyTitle": "No hay ningún lote activo",
  "issues.intake.batches.emptyDescription":
    "Un lote es el reconocimiento finito de instantáneas exactas de incidencias. No autoriza una Campaña.",
  "issues.intake.field.revokeReason": "Motivo de revocación",
  "issues.intake.field.revokeReasonPlaceholder":
    "opcional; por defecto, el operador revocó el lote de incidencias",
  "issues.intake.batch.meta":
    "revisión de política {revision} · {count} incidencia(s) · caduca {date}",
  "issues.intake.batch.remaining":
    "Incidencias restantes: {issues}; coste restante: {cost} micros. El reconocimiento no concede autoridad de ejecución ni de fusión.",
  "issues.intake.batch.proposalIntake": "Admisión de propuesta",
  "issues.intake.batch.proposalRecorded":
    "registrada. El inicio de Campaña sigue siendo independiente.",
  "issues.intake.revokingBatch": "Revocando…",
  "issues.intake.revokeBatch": "Revocar lote",
  "issues.intake.notice.batchRevoked":
    "Lote revocado. Se conservan las reservas existentes.",
  "issues.intake.error.revoke": "No se pudo revocar el lote.",
  "issues.intake.defaultRevokeReason":
    "el operador revocó el lote de incidencias",
  "issues.intake.item.meta": "autor {author} (ID {id}, {association})",
  "issues.intake.item.digest": "resumen",
  "issues.intake.eligibility.eligible": "ELEGIBLE",
  "issues.intake.eligibility.blocked": "BLOQUEADA",

  "issues.intake.queue.title": "Cola de conciliación duradera",
  "issues.intake.queue.description":
    "Un despacho comprueba directamente en GitHub que la instantánea siga vigente y puede crear una propuesta REVIEW_PLAN ordinaria. La ejecución sigue deshabilitada; una Campaña sigue requiriendo una aprobación explícita independiente.",
  "issues.intake.queue.attempt": "intento {attempts}/{max}",
  "issues.intake.queue.next": " · próximo {date}",
  "issues.intake.queue.proposal": "Propuesta",
  "issues.intake.queue.lead": "Lead",
  "issues.intake.queue.noCampaign": "no se inició ninguna Campaña.",
  "issues.intake.checkingFreshness": "Comprobando vigencia…",
  "issues.intake.createProposal": "Crear propuesta",
  "issues.intake.notice.proposalCreated":
    "Propuesta {id} creada como {mode}. No se inició ninguna Campaña y no se realizó ninguna llamada al proveedor.",
  "issues.intake.notice.proposalReplayed":
    "Elemento de la cola reproducido desde su propuesta confirmada. No se inició ninguna Campaña.",
  "issues.intake.error.reconciliation": "Conciliación {status}",
  "issues.intake.error.reconciliationReasons":
    "Conciliación {status}: {reasons}",
  "issues.intake.error.dispatch":
    "La conciliación de incidencias falló antes de crear una propuesta.",
  "issues.intake.audit.title": "Auditoría de admisión de incidencias ({count})",
  "issues.intake.audit.by": "por {actor}",

  "settings.language.title": "Idioma",
  "settings.language.description":
    "Elige el idioma de los controles, etiquetas y mensajes de Office. Los identificadores de Core, los códigos de estado, las rutas de proveedores y el contenido de los repositorios nunca se traducen.",
  "settings.language.label": "Idioma de la interfaz",
  "settings.language.note":
    "La preferencia se guarda en este dispositivo y se aplica de inmediato.",

  "access.loading": "Cargando acceso y sesiones de dispositivos…",
  "access.error.load": "El estado de acceso no está disponible.",
  "access.error.unknownTitle": "Estado de acceso desconocido",
  "access.error.unknownDescription": "Core no devolvió información de acceso.",
  "access.local.title": "Acceso local",
  "access.local.description": "Estado de acceso de Office según Core",
  "access.local.refresh": "Actualizar estado",
  "access.local.sessionNote":
    "Office usa una sesión de navegador independiente y revocable. La credencial de recuperación del operador no se guarda en este navegador.",
  "access.remote.title": "Acceso remoto privado",
  "access.remote.configured":
    "El acceso remoto privado está configurado. Core no puede comprobar la salud de Tailscale a través del límite aislado de solo socket; abre el endpoint HTTPS privado para confirmar la ruta de Serve. Factory sigue exigiendo su propia sesión de dispositivo inscrita.",
  "access.remote.connected":
    "Core puede alcanzar el endpoint privado de salud de Office. Esto solo confirma la ruta de Serve actual; Factory sigue exigiendo su propia sesión de dispositivo inscrita.",
  "access.remote.disconnected":
    "Core no puede alcanzar el endpoint privado de salud de Office configurado. Revisa el servicio de Tailscale, la configuración de Serve y el endpoint HTTPS privado en `docs/operations/compose-deployment.md`.",
  "access.remote.unknown":
    "No se pudo verificar la conectividad con Tailscale. Revisa el servicio y el endpoint HTTPS privado en `docs/operations/compose-deployment.md`. No trates la pertenencia a la tailnet como una sesión de Factory.",
  "access.remote.disabled":
    "El acceso remoto está deshabilitado. Para habilitarlo, sigue la configuración opcional del overlay de Tailscale en `docs/operations/compose-deployment.md`.",
  "access.remote.endpoint": "Endpoint HTTPS privado:",
  "access.remote.noEndpoint":
    "Actualmente no hay ningún endpoint HTTPS privado configurado.",
  "access.remote.localAvailable":
    "La conexión local de Office sigue disponible. El overlay de Tailscale no publica los servicios de Core, Worker ni runtime.",
  "access.remote.guidanceTitle":
    "Configuración HTTPS de Tailscale y privacidad",
  "access.remote.guidance":
    "Habilita MagicDNS y los certificados HTTPS en la configuración de tu tailnet. Los nombres de host de los certificados de Tailscale se publican en los registros públicos de Certificate Transparency, por lo que el nombre de host del dispositivo puede ser visible públicamente. El certificado no publica Factory: Office permanece privado dentro de la tailnet y Funnel sigue deshabilitado.",
  "access.devices.title": "Dispositivos inscritos",
  "access.devices.description":
    "Cada navegador y teléfono recibe su propia sesión.",
  "access.devices.pair": "Emparejar dispositivo",
  "access.devices.preparing": "Preparando…",
  "access.devices.revokeAll": "Revocar todos los dispositivos",
  "access.devices.revokeAllConfirm":
    "¿Revocar todas las sesiones de dispositivos inscritos, incluido este dispositivo? Tendrás que inscribirlo de nuevo.",
  "access.devices.emptyTitle": "No hay otros dispositivos inscritos",
  "access.devices.emptyDescription":
    "Empareja un teléfono u otro navegador para crear una sesión independiente.",
  "access.devices.refreshNote":
    "La lista de dispositivos se actualiza cada cinco segundos. La última actividad y la caducidad provienen de Core.",
  "access.pairing.scanTitle": "Escanea con la cámara del teléfono",
  "access.pairing.scanDescription":
    "Confirma que este código coincide en ambas pantallas antes de aprobar el dispositivo pendiente.",
  "access.pairing.verificationCode": "Código de verificación",
  "access.pairing.expires": "Caduca",
  "access.pairing.qrNote":
    "El QR solo contiene un identificador de desafío aleatorio. No concede acceso. Aquí se requiere aprobación antes de que Core cree una sesión para el teléfono.",
  "access.pairing.cancel": "Cancelar código de emparejamiento",
  "access.pairing.createdNotice":
    "Desafío creado. Caduca automáticamente y solo se puede usar una vez.",
  "access.pairing.cancelledNotice":
    "Código de emparejamiento cancelado. No se puede reclamar ni aprobar.",
  "access.pairing.createError":
    "No se pudo crear un desafío de emparejamiento.",
  "access.pairing.cancelError":
    "No se pudo cancelar el código de emparejamiento.",
  "access.pairing.revokeAllError":
    "No se pudieron revocar las sesiones de dispositivos.",
  "access.pairing.qrError":
    "No se pudo renderizar el código de emparejamiento.",
  "access.pairing.qrAria":
    "Código QR de emparejamiento de dispositivo de un solo uso",
  "access.audit.title": "Actividad de seguridad",
  "access.audit.description":
    "Eventos recientes de sesiones y emparejamiento registrados por Core.",
  "access.audit.emptyTitle": "Aún no hay eventos de seguridad",
  "access.audit.emptyDescription":
    "La creación, rotación y revocación de sesiones y las decisiones de emparejamiento aparecen aquí.",
  "access.audit.by": "por {actor}",
  "access.audit.unknownDevice": "Dispositivo desconocido",
  "access.audit.created": "Sesión creada",
  "access.audit.rotated": "Sesión rotada",
  "access.audit.revoked": "Sesión revocada",
  "access.audit.revokedAll": "Todas las sesiones revocadas",
  "access.audit.claimed": "Emparejamiento reclamado",
  "access.audit.approved": "Emparejamiento aprobado",
  "access.audit.rejected": "Emparejamiento rechazado",
  "access.audit.cancelled": "Emparejamiento cancelado",
  "access.audit.consumed": "Emparejamiento completado",
  "access.audit.revocationRequested": "Revocación solicitada",
  "access.device.verifyCodeBefore": "Verifica el código",
  "access.device.verifyCodeAfter": "en ambos dispositivos antes de aprobar.",
  "access.device.enterCode": "Introduce el código que muestra el teléfono",
  "access.device.confirmCodeAria":
    "Confirma el código de verificación que muestra el teléfono",
  "access.device.approvedWaiting":
    "Aprobado. Se espera que el teléfono complete el intercambio de un solo uso; la aprobación caduca si no se recoge.",
  "access.device.lastActivity": "Última actividad",
  "access.device.expires": "caduca el {date}",
  "access.device.approve": "Aprobar dispositivo",
  "access.device.reject": "Rechazar",
  "access.device.cancelApproval": "Cancelar aprobación",
  "access.device.signOut": "Cerrar sesión",
  "access.device.revoke": "Revocar",
  "access.device.signOutConfirm":
    "¿Cerrar la sesión de este dispositivo? Tendrás que inscribirlo de nuevo.",
  "access.device.revokeConfirm": "¿Revocar la sesión del dispositivo {name}?",
  "access.device.actionError": "Falló la acción sobre el dispositivo.",
  "access.device.unavailable": "No disponible",

  "pair.title": "Empareja este dispositivo",
  "pair.missingChallenge":
    "A este enlace de emparejamiento le falta su desafío de un solo uso. Pide al propietario que cree un nuevo código QR.",
  "pair.waitingOwner":
    "La aprobación está pendiente en el dispositivo del propietario inscrito. Verifica que el código coincida antes de aprobar.",
  "pair.verificationCode": "Código de verificación",
  "pair.waitingStatus":
    "Esperando la aprobación del propietario. Mantén esta página abierta; esta solicitud de un solo uso no se guarda en el almacenamiento del navegador.",
  "pair.approved": "Aprobación recibida. Abriendo Factory Office…",
  "pair.rejected":
    "El propietario rechazó esta solicitud de dispositivo. Pídele que cree un nuevo código de emparejamiento.",
  "pair.expired":
    "Esta solicitud de dispositivo caducó. Pide al propietario que cree un nuevo código de emparejamiento.",
  "pair.cancelled":
    "El propietario canceló esta solicitud de emparejamiento. Pídele que cree un nuevo código de emparejamiento.",
  "pair.confirmOnOwner":
    "Confirma esta solicitud en la Factory Office del propietario antes de que el teléfono reciba su propia sesión segura.",
  "pair.deviceName": "Nombre del dispositivo",
  "pair.deviceNamePlaceholder": "Mi teléfono",
  "pair.defaultDeviceName": "Dispositivo móvil",
  "pair.requesting": "Solicitando aprobación…",
  "pair.request": "Solicitar aprobación del propietario",
  "pair.errorStatus": "No se pudo comprobar el estado de la aprobación.",
  "pair.errorClaim":
    "Este desafío de emparejamiento no es válido o ha caducado.",
  "pair.privacyNote":
    "El identificador del desafío se elimina del historial del navegador antes de que Office contacte con Core. No concede acceso; se requiere la aprobación del propietario.",
  "pair.return": "Volver a Factory",

  "decisions.title": "Bandeja de decisiones",
  "decisions.filter.project": "Proyecto",
  "decisions.filter.allProjects": "Todos los Proyectos",
  "decisions.description":
    "Trabajo respaldado por Core que requiere una decisión o conocimiento del operador. Nada de lo que aparece aquí se infiere de la prosa de un proveedor.",
  "decisions.actionableCount": "Requieren acción: {count}",
  "decisions.awarenessCount": "Para conocimiento: {count}",
  "decisions.asOf": "a fecha de {date}",
  "decisions.loading": "Cargando decisiones…",
  "decisions.error.load": "No se pudieron cargar las decisiones de Core.",
  "decisions.needsAction": "Requiere acción",
  "decisions.needsActionHint": "Solo se muestran operaciones y enlaces de Core",
  "decisions.emptyActionableTitle": "No hay nada que requiera acción",
  "decisions.emptyActionableDescription":
    "Las aprobaciones, las reparaciones de Quality Gate y el uso sin resolver aparecen cuando Core los registra.",
  "decisions.awareness": "Para conocimiento",
  "decisions.awarenessHint":
    "Solo monitorización; no se expone ninguna acción del operador",
  "decisions.emptyAwarenessTitle":
    "No hay trabajo en segundo plano sin resolver",
  "decisions.emptyAwarenessDescription":
    "Las sesiones de proveedor activas o huérfanas, las ejecuciones fallidas y las acciones que requieren intervención humana aparecen aquí.",
  "decisions.target.campaigns": "Abrir campañas",
  "decisions.target.lead": "Abrir Lead",
  "decisions.target.campaign": "Abrir campaña",
  "decisions.target.runtime": "Abrir el entorno de ejecución",
  "decisions.target.action": "Abrir acción",
  "decisions.target.default": "Abrir destino",
  "decisions.target.request": "Abrir solicitud",
  "decisions.subject": "Sujeto {id}",
  "decisions.refresh": "Actualizar",
  "decisions.live": "Proyección de Core en vivo",
  "decisions.stale": "Mostrando la última proyección cargada",
  "decisions.lastLoaded": "Última carga {date}",
  "decisions.offlineTitle": "Factory Core no está accesible",
  "decisions.offlineDetail":
    "Las acciones están deshabilitadas hasta que Core sea accesible. Los elementos mostrados son la última proyección cargada, no el estado en vivo.",
  "decisions.offlineActions":
    "Las acciones no están disponibles mientras Core no sea accesible.",
  "decisions.connectionError":
    "El navegador no pudo contactar con Factory Core.",
  "decisions.error.unauthorized":
    "Esta sesión de dispositivo no está autorizada para leer decisiones. Vuelve a inscribir o desbloquear este dispositivo.",
  "decisions.severity.critical": "Crítico",
  "decisions.severity.attention": "Atención",
  "decisions.severity.info": "Información",
  "decisions.context": "Contexto de la decisión",
  "decisions.project": "Proyecto",
  "decisions.campaign": "Campaña",
  "decisions.risk": "Riesgo",
  "decisions.change": "Cambio propuesto",
  "decisions.workUnits": "Unidades de trabajo",
  "decisions.acceptanceCriteria": "Comprobaciones de aceptación",
  "decisions.negativeCases": "Casos negativos",
  "decisions.paths": "Rutas",
  "decisions.impact": "Impacto en presupuesto y permisos",
  "decisions.budget": "Uso medido",
  "decisions.permissions": "Permisos",
  "decisions.executionMode": "Modo de ejecución",
  "decisions.route": "Ruta de modelo",
  "decisions.tools": "Herramientas permitidas",
  "decisions.delegation": "Delegación",
  "decisions.noBudget": "No hay uso medido registrado.",
  "decisions.noPermissions": "No hay permiso de ejecución registrado.",
  "decisions.actionUnavailable": "Bloqueado o no disponible:",
  "decisions.actionUnavailableDetail":
    "Core informa de una condición bloqueante de autoridad o evidencia. Sigue el espacio de trabajo enlazado; la Bandeja no la omitirá.",
  "decisions.evidence": "Evidencia e identificadores",
  "decisions.evidenceSummary": "Evidencia clave",
  "decisions.revision": "Revisión",
  "decisions.staleTitle": "El estado cambió",
  "decisions.staleBody":
    "El estado de Core cambió desde que se cargó este elemento. Revisa el elemento actualizado y vuelve a confirmar la acción.",
  "decisions.actions": "Acciones disponibles",
  "decisions.noActions":
    "No se expone ninguna mutación de la Bandeja para este elemento. Usa el espacio de trabajo enlazado para inspeccionarlo.",
  "decisions.measured": "medido",
  "decisions.unmeasured": "Sin medir",
  "decisions.budget.usage": "Uso",
  "decisions.action.approveIntake": "Aprobar plan congelado…",
  "decisions.action.approveIntakeSubmit": "Aprobar e iniciar campaña",
  "decisions.action.approved":
    "Core aprobó el plan congelado exacto e inició la campaña.",
  "decisions.action.approveIntakeConsequence":
    "Esto crea una campaña con el plan congelado, la revisión de perfil, la ruta y el presupuesto exactos. Core rechaza una identidad obsoleta; no se puede deshacer desde la Bandeja.",
  "decisions.action.rationale": "Motivo de la decisión",
  "decisions.action.rationaleHelp":
    "Core lo registra con la aprobación. No altera el plan congelado.",
  "decisions.action.confirmApprove":
    "He revisado el plan congelado, la revisión de perfil, el alcance y los criterios de aceptación.",
  "decisions.action.requiredRationale": "Se requiere un motivo.",
  "decisions.action.cancelIntake": "Cancelar solicitud…",
  "decisions.action.cancelIntakeSubmit": "Cancelar solicitud",
  "decisions.action.intakeCancelled":
    "Core registró la cancelación de la solicitud.",
  "decisions.action.cancelIntakeConsequence":
    "Esto retira la solicitud de Lead asociada a la solicitud de intake. No cancela una campaña ya autorizada.",
  "decisions.action.reason": "Motivo",
  "decisions.action.reasonHelp": "Core lo registra con la decisión.",
  "decisions.action.confirmWithdraw":
    "Entiendo que esto retira la solicitud en el límite de Lead y no se puede deshacer aquí.",
  "decisions.action.requiredReason": "Se requiere un motivo.",
  "decisions.action.withdrawLead": "Retirar solicitud…",
  "decisions.action.withdrawLeadSubmit": "Retirar solicitud",
  "decisions.action.leadWithdrawn": "Core registró la retirada de Lead.",
  "decisions.action.withdrawLeadConsequence":
    "Esto registra una retirada autoritativa en el límite de Lead. Una campaña ya iniciada no se puede retirar aquí.",
  "decisions.action.cancelCampaign": "Cancelar campaña…",
  "decisions.action.cancelCampaignSubmit": "Cancelar campaña",
  "decisions.action.campaignCancelled":
    "Core registró la cancelación de la campaña.",
  "decisions.action.cancelCampaignConsequence":
    "Esto cancela la campaña y sus registros activos. La terminación del proveedor puede quedar sin confirmar; inspecciona la campaña después.",
  "decisions.action.confirmCampaignCancel":
    "Entiendo que la cancelación detiene la campaña; la terminación del proveedor puede quedar sin confirmar.",
  "decisions.action.completed": "Core registró la decisión.",
  "decisions.action.noConsequence":
    "Core registra esta operación. Revisa la proyección actualizada después.",
  "decisions.action.staleMissing":
    "Este elemento ya no está en la Bandeja. Puede que otro operador lo haya resuelto.",
  "decisions.action.alreadyStarted": "Ya se inició una campaña.",
  "decisions.action.requiredConfirmation":
    "Confirma la consecuencia antes de continuar.",
  "decisions.action.error": "La operación de Core falló.",
  "decisions.action.offline":
    "El navegador no pudo contactar con Factory Core. La acción no se envió.",
  "decisions.action.unauthorized":
    "Este dispositivo no está autorizado para esa operación de Core. Desbloquea o vuelve a inscribir el dispositivo.",
  "decisions.action.busy": "Aplicando…",
  "decisions.action.close": "Cerrar",
  "decisions.action.planHash": "Hash exacto del plan",
  "decisions.action.profileRevision": "Revisión exacta del perfil",
  "decisions.action.profileHash": "Hash exacto del perfil",
  "decisions.action.modelResolved": "Core liberó la reserva del modelo.",
  "decisions.action.unsupported":
    "Este tipo de acción de Core no está disponible en esta revisión de Office:",

  "projects.title": "Proyectos",
  "projects.description":
    "Conecta un repositorio autorizado de GitHub, importa un repositorio local de la raíz gestionada aprobada o registra una URL Git pública. Core realiza la importación y congela el commit base actual; el registro no concede autoridad de ejecución.",
  "projects.error.load": "No se pudieron cargar los proyectos.",
  "projects.error.register": "Falló el registro del proyecto.",
  "projects.error.configLoad":
    "No se pudo cargar la configuración del proyecto.",
  "projects.error.configSave":
    "Falló la actualización de la configuración del proyecto.",
  "projects.register.title": "Registrar un proyecto Git",
  "projects.register.label":
    "URL del repositorio Git HTTPS (o ruta gestionada)",
  "projects.register.submit": "Registrar proyecto",
  "projects.register.busy": "Registrando…",
  "projects.register.notice": "Se registró {id} en el commit base {commit}.",
  "projects.list.title": "Proyectos registrados ({count})",
  "projects.list.empty": "No hay proyectos registrados.",
  "projects.table.label": "Proyectos registrados",
  "projects.table.id": "ID",
  "projects.table.repository": "Repositorio",
  "projects.table.baseCommit": "Commit base",
  "projects.table.created": "Creado",
  "projects.table.actions": "Acciones",
  "projects.browseFiles": "Explorar archivos",
  "projects.configure": "Configurar",
  "projects.configure.running": "Configurando…",
  "projects.configure.notice": "{name} se configuró automáticamente.",
  "projects.configure.error":
    "No se pudo configurar automáticamente el proyecto.",
  "projects.detail.syncTitle": "Sincronización del repositorio",
  "projects.detail.syncState": "Estado",
  "projects.detail.syncRemote": "Remoto",
  "projects.detail.syncBranch": "Rama",
  "projects.detail.syncLocalBase": "Commit base local",
  "projects.detail.syncRemoteCommit": "Commit remoto",
  "projects.detail.syncLastFetched": "Última comprobación",
  "projects.detail.syncNever": "Aún no comprobado",
  "projects.detail.syncUpdate": "Actualizar proyecto",
  "projects.detail.syncing": "Comprobando remoto…",
  "projects.detail.syncUpdated": "El proyecto está actualizado.",
  "projects.detail.syncBehindNotice":
    "Base del proyecto actualizada al último commit remoto.",
  "projects.detail.syncDiverged":
    "La base local y el remoto divergen; Core no sobrescribió la base local.",
  "projects.detail.syncError": "Falló la comprobación remota: {error}",
  "projects.detail.syncLocalOnly":
    "Este proyecto no tiene remoto; se gestiona localmente.",
  "projects.detail.configure": "Configurar proyecto",
  "projects.detail.configuring": "Configurando…",
  "projects.detail.charterTitle": "Estatuto de autonomía",
  "projects.detail.charterDescription":
    "Límites versionados y acciones reservadas para la autonomía delegada del proyecto.",
  "projects.detail.charterEmpty":
    "Aún no se ha registrado un estatuto de autonomía.",
  "projects.detail.charterLoadError":
    "No se pudo cargar el estatuto de autonomía.",
  "projects.detail.charterSaveError":
    "No se pudo guardar el estatuto de autonomía.",
  "projects.detail.charterSaved": "Estatuto de autonomía guardado.",
  "projects.detail.charterCreate": "Crear estatuto de autonomía",
  "projects.detail.charterSave": "Guardar estatuto de autonomía",
  "projects.detail.charterSaving": "Guardando estatuto de autonomía…",
  "projects.detail.charterRevision": "Revisión {revision}",
  "projects.detail.charterActive": "Activo",
  "projects.detail.charterInactive": "Inactivo",
  "projects.detail.charterScope": "Resumen del alcance",
  "projects.detail.charterExcluded": "Rutas excluidas",
  "projects.detail.charterBudgets": "Presupuestos",
  "projects.detail.charterMaxCost": "Coste máximo (micros)",
  "projects.detail.charterMaxWallClock": "Tiempo máximo (segundos)",
  "projects.detail.charterMaxRepair": "Ciclos de reparación máximos",
  "projects.detail.charterMaxToolInstalls":
    "Instalaciones de herramientas máximas",
  "projects.detail.charterAllowedEffects": "Efectos externos permitidos",
  "projects.detail.charterReservedActions": "Acciones reservadas",
  "projects.detail.configured": "Proyecto configurado automáticamente.",
  "projects.detail.configureError":
    "Falló la configuración automática del proyecto.",
  "projects.detail.excludedPaths": "Rutas excluidas",
  "projects.detail.excludedPathsHelp":
    "Todas las rutas del repositorio son editables por defecto. Añade rutas o globs que el Lead no deba modificar; las rutas sensibles siempre quedan excluidas.",
  "projects.detail.excludedPathsPlaceholder":
    "generated, docs/private.md, *.snap",
  "projects.detail.savePolicy": "Guardar exclusiones",
  "projects.detail.policySaved": "Exclusiones guardadas.",
  "projects.detail.policyError": "No se pudieron guardar las exclusiones.",
  "projects.detail.capabilitiesReadOnly":
    "El Lead las elige automáticamente al configurar; cámbialas hablando con el Lead.",
  "projects.detail.qualityProfileReadOnly":
    "Contrato de verificación derivado automáticamente; no se elige a mano.",
  "projects.config.title": "Configuración del proyecto — {id}",
  "projects.config.revision": "Revisión {revision}",
  "projects.config.base": "base",
  "projects.config.hash": "hash",
  "projects.config.allowedPaths":
    "Boundary del repositorio (límite exterior, separado por comas)",
  "projects.config.allowedPathsPlaceholder": ".",
  "projects.config.allowedPathsHelp":
    "`.` significa la raíz del repositorio desechable. Es sólo el límite exterior: el Planner decide las rutas exactas de cada unidad del WorkGraph y Office las muestra en modo lectura en la Campaña. No enumeres archivos aquí.",
  "projects.config.allowedPathsDefaultNote":
    "Un campo vacío usa `.` (el boundary de la raíz del repositorio) al guardar.",
  "projects.config.capabilities": "Capacidades",
  "projects.config.qualityProfile": "Perfil de calidad",
  "projects.config.active": "Activo",
  "projects.config.save": "Guardar configuración del proyecto",
  "projects.config.saving": "Guardando…",
  "projects.config.notice":
    "Configuración del proyecto revisión {revision} guardada ({hash}).",
  "projects.count": "{count} proyectos",
  "projects.countOne": "{count} proyecto",
  "projects.openIssues": "Integración con GitHub",
  "projects.import.title": "Añadir un proyecto",
  "projects.import.description":
    "Importa un repositorio autorizado de GitHub mediante la conexión cifrada de Core, importa un repositorio dentro de la raíz gestionada aprobada o registra una URL Git pública. Core realiza la importación; la Office nunca recibe un token.",
  "projects.import.loading": "Cargando opciones de importación…",
  "projects.import.tab.github": "GitHub",
  "projects.import.tab.local": "Repositorio local",
  "projects.import.tab.url": "URL Git pública",
  "projects.import.name": "Nombre del proyecto (opcional)",
  "projects.import.namePlaceholder":
    "Se deriva del repositorio cuando está vacío",
  "projects.import.github.connected": "Conectado",
  "projects.import.github.disconnectedTitle": "GitHub no está conectado",
  "projects.import.github.disconnectedBody":
    "Configura un token cifrado en la integración con GitHub antes de importar un repositorio público o privado. La Office nunca recibe el token.",
  "projects.import.github.openSettings": "Abrir integración con GitHub",
  "projects.import.github.login": "Sesión iniciada como {login}",
  "projects.import.github.scopes": "Ámbitos informados: {scopes}",
  "projects.import.github.scopesUnreported":
    "Este token no informa ámbitos; GitHub informa el acceso específico por repositorio.",
  "projects.import.github.revision": "Revisión de conexión {revision}",
  "projects.import.github.appUnavailable":
    "La incorporación mediante GitHub App y OAuth no está implementada. Solo la conexión por token existente puede listar e importar repositorios.",
  "projects.import.github.searchLabel": "Buscar un repositorio autorizado",
  "projects.import.github.searchPlaceholder": "propietario/repositorio",
  "projects.import.github.search": "Buscar repositorios",
  "projects.import.github.loading": "Cargando repositorios…",
  "projects.import.github.empty": "No hay repositorios autorizados",
  "projects.import.github.emptyDescription":
    "El token no ve ningún repositorio que coincida con esta búsqueda. Revisa el acceso del token; Factory no lo amplía.",
  "projects.import.github.rateLimited":
    "El límite de GitHub está agotado hasta {until}.",
  "projects.import.github.defaultBranch": "Rama por defecto",
  "projects.import.github.pushed": "Último push {date}",
  "projects.import.github.connect": "Importar repositorio",
  "projects.import.github.connecting": "Importando…",
  "projects.import.github.notice": "Se importó {name}. Abriendo su resumen.",
  "projects.import.github.error":
    "No se pudieron cargar los repositorios autorizados.",
  "projects.import.github.errorConnect":
    "Falló la importación del repositorio.",
  "projects.import.local.disabledTitle":
    "La importación local está deshabilitada",
  "projects.computer.description":
    "Selecciona una carpeta de este equipo. Factory la copia al almacenamiento gestionado, inicializa Git si hace falta y la registra como Proyecto.",
  "projects.computer.select": "Seleccionar carpeta de este equipo",
  "projects.computer.preparing": "Preparando carpeta…",
  "projects.computer.note":
    "El navegador abre el selector de carpetas del sistema operativo. Se omiten carpetas de dependencias y compilación; el historial Git se conserva si la carpeta contiene .git.",
  "projects.computer.unsupported":
    "Este navegador no puede abrir un selector de carpetas local. Usa Chrome o Edge, o registra una URL de repositorio.",
  "projects.computer.error": "No se pudo importar la carpeta.",
  "projects.computer.fileTooLarge":
    "{name} supera el límite de 64 MB por archivo.",
  "projects.computer.tooLarge":
    "La carpeta supera el límite de 512 MB / 20.000 archivos.",
  "projects.computer.emptyFolder": "La carpeta seleccionada está vacía.",
  "projects.import.local.path": "Ruta absoluta del repositorio local",
  "projects.import.local.submit": "Importar repositorio local",
  "projects.import.local.busy": "Importando…",
  "projects.import.url.label": "URL HTTPS de repositorio Git público",
  "projects.import.url.help":
    "Úsala para un host Git público sin credenciales. Un repositorio privado de GitHub debe importarse desde la pestaña GitHub para que Core reutilice la conexión cifrada.",
  "projects.visibility.public": "público",
  "projects.visibility.private": "privado",
  "projects.search.label": "Buscar proyectos",
  "projects.search.placeholder": "Nombre, propietario o repositorio",
  "projects.search.clear": "Borrar búsqueda",
  "projects.list.emptyDescription":
    "Conecta un repositorio autorizado de GitHub o importa un repositorio de la raíz gestionada aprobada para crear el primer proyecto.",
  "projects.list.emptyAction": "Conectar GitHub",
  "projects.list.noMatches": "Ningún proyecto coincide con esta búsqueda",
  "projects.table.project": "Proyecto",
  "projects.table.source": "Origen",
  "projects.table.branch": "Rama por defecto",
  "projects.table.registered": "Registrado",
  "projects.detail.open": "Abrir resumen",
  "projects.detail.back": "Volver a Proyectos",
  "projects.detail.loading": "Cargando el resumen del proyecto…",
  "projects.detail.error": "No se pudo cargar el resumen del proyecto.",
  "projects.detail.errorTitle": "Resumen del proyecto no disponible",
  "projects.detail.notFound": "Proyecto no encontrado",
  "projects.detail.browseFiles": "Explorar archivos",
  "projects.detail.active": "Activo",
  "projects.detail.inactive": "Inactivo",
  "projects.detail.localRepository":
    "Repositorio en almacenamiento gestionado por Factory",
  "projects.detail.sourceTitle": "Origen y revisión",
  "projects.detail.sourceUrl": "URL de origen",
  "projects.detail.defaultBranch": "Rama por defecto",
  "projects.detail.baseCommit": "Commit base congelado",
  "projects.detail.created": "Registrado",
  "projects.detail.lastActivity": "Última actividad",
  "projects.detail.noActivity": "Aún no hay actividad registrada",
  "projects.detail.remoteOrigin": "Origen Git local",
  "projects.detail.connection": "Conexión con GitHub",
  "projects.detail.login": "Sesión iniciada como {login}",
  "projects.detail.scopes": "Ámbitos informados: {scopes}",
  "projects.detail.scopesUnreported":
    "Este token no informa ámbitos; el acceso queda limitado a lo que GitHub le conceda.",
  "projects.detail.connectionRevision": "Revisión de conexión {revision}",
  "projects.detail.connectionNotApplicable":
    "Este proyecto local no usa una conexión con GitHub.",
  "projects.detail.binding": "Repositorio vinculado",
  "projects.detail.boundAt": "Vinculado",
  "projects.detail.sync": "Sincronización de issues",
  "projects.detail.notSynced": "No hay sincronización de issues registrada.",
  "projects.detail.notBound":
    "Este proyecto no está vinculado a un repositorio de GitHub. La sincronización de issues no está disponible.",
  "projects.detail.activityTitle": "Campañas y decisiones",
  "projects.detail.activeCampaigns": "Campañas activas: {count}",
  "projects.detail.noActiveCampaigns": "No hay campañas activas.",
  "projects.detail.pendingDecisions": "Decisiones pendientes: {count}",
  "projects.detail.noPendingDecisions": "No hay decisiones pendientes.",
  "projects.detail.capabilitiesTitle": "Herramientas y capacidades",
  "projects.detail.noCapabilities":
    "No se concede ninguna capacidad. Configúralas explícitamente antes de ejecutar.",
  "projects.detail.qualityProfile": "Perfil de calidad",
  "projects.detail.configRevision": "Revisión de configuración",
  "projects.detail.allowedPaths": "Boundary del repositorio (límite exterior)",
  "projects.detail.toolingTitle": "Descubrimiento de toolchain",
  "projects.detail.toolingDescription":
    "Un escaneo acotado lee manifiestos conocidos del commit base congelado. El resultado es evidencia orientativa, no prueba de que un comando funcione ni una concesión de capacidad.",
  "projects.detail.scan": "Escanear repositorio",
  "projects.detail.rescan": "Volver a escanear",
  "projects.detail.scanning": "Escaneando…",
  "projects.detail.scanNotice": "El escaneo registró {count} toolchain(s).",
  "projects.detail.noDiscovery":
    "No hay un escaneo registrado. Ejecuta uno para inspeccionar la evidencia de manifiestos en el commit base.",
  "projects.detail.discoveryMeta": "Escaneado {commit} el {date}.",
  "projects.detail.discoveryStale": "El commit base ha avanzado",
  "projects.detail.noToolchains":
    "No se encontró ningún manifiesto de toolchain conocido. No se sugiere ninguna capacidad ni comprobación.",
  "projects.detail.advisory":
    "La evidencia se limita a este escaneo acotado de manifiestos. Procedencia:",
  "projects.detail.suggestedCapabilities": "Capacidades sugeridas",
  "projects.detail.suggestedChecks": "Comprobaciones seguras sugeridas",
  "projects.detail.noSuggestedChecks":
    "No se dedujo ningún comando de comprobación a partir de la evidencia disponible.",
  "projects.detail.allowedPathsRequired":
    "Boundary del repositorio (límite exterior) para las capacidades sugeridas",
  "projects.detail.allowedPathsHelp":
    "`.` es la raíz del repositorio desechable y sólo el límite exterior. El Planner decide las rutas exactas de las unidades del WorkGraph; Office las muestra en modo lectura en la Campaña. Deja el campo vacío para enviar `.`.",
  "projects.detail.allowedPathsEmptyNote":
    "No hay un boundary de proyecto más estrecho guardado; `.` representa la raíz del repositorio desechable.",
  "projects.detail.applyCapabilities": "Aplicar capacidades sugeridas",
  "projects.detail.applying": "Aplicando…",
  "projects.detail.applied":
    "Las capacidades sugeridas se añadieron a la revisión de configuración del proyecto.",
  "projects.detail.errorScan": "Falló el descubrimiento de toolchain.",
  "projects.detail.errorApply":
    "No se pudieron aplicar las capacidades sugeridas. Actualiza el resumen y reintenta.",
  "projects.detail.checkId": "Comprobación",
  "projects.detail.checkKind": "Tipo",
  "projects.detail.checkCommand": "Comando",
  "projects.detail.technical": "Detalles técnicos",
  "projects.detail.projectId": "ID del proyecto",
  "projects.detail.repositoryPath": "Ruta del repositorio gestionado",
  "projects.detail.identity": "Identidad del repositorio",
  "projects.detail.sourceKey": "Clave de identidad del origen",
  "projects.detail.configHash": "Hash de configuración",

  "runs.title": "Ejecuciones",
  "runs.description":
    "Las ejecuciones se crean desde una campaña autorizada. Pon en cola un intento por cada ejecución en cola; el arrendamiento y la ejecución del Worker se observan aquí y la Office no los activa.",
  "runs.error.load": "No se pudieron cargar las ejecuciones.",
  "runs.error.queue": "Falló la puesta en cola del intento.",
  "runs.section.allRuns": "Todas las ejecuciones ({count})",
  "runs.list.empty":
    "Aún no hay ejecuciones. Autoriza una campaña y pon una ejecución en cola primero.",
  "runs.table.label": "Ejecuciones",
  "runs.table.run": "Ejecución",
  "runs.table.campaign": "Campaña",
  "runs.table.status": "Estado",
  "runs.table.attempts": "Intentos",
  "runs.table.created": "Creada",
  "runs.table.control": "Control",
  "runs.queue": "Poner intento en cola",
  "runs.queueing": "Poniendo en cola…",
  "runs.attemptQueued": "intento en cola",
  "runs.section.allAttempts": "Todos los intentos ({count})",
  "runs.attempts.empty": "No hay intentos en cola.",
  "runs.table.attempt": "Intento",
  "runs.notice.queued":
    "Intento {attempt} puesto en cola para la ejecución {run}.",

  "workers.title": "Trabajadores",
  "workers.description":
    "Solo credenciales de Worker registradas. Esta vista no inventa estado de actividad, latido ni ejecución.",
  "workers.error.load": "No se pudieron cargar los trabajadores.",
  "workers.section.registered": "Trabajadores registrados ({count})",
  "workers.list.empty": "No hay trabajadores registrados.",
  "workers.table.label": "Trabajadores registrados",
  "workers.table.worker": "Trabajador",
  "workers.table.credentialUpdated": "Credencial actualizada",

  "runtime.title": "Actividad y telemetría",
  "runtime.description":
    "Proyecciones duraderas de Core para sesiones de proveedor, reservas de llamadas a modelos, limpieza y telemetría. Un registro ausente no demuestra que la limpieza haya tenido éxito.",
  "runtime.meta.coreHealthy": "Core en buen estado",
  "runtime.meta.coreUnavailable": "Core no disponible",
  "runtime.meta.coreVersion": "Core {version}",
  "runtime.meta.fetched": "Obtenido {date}",
  "runtime.meta.workers": "Trabajadores registrados: {count}",
  "runtime.actions.inbox": "Bandeja de decisiones",
  "runtime.actions.settings": "Configuración",
  "runtime.error.load": "No se pudo cargar el estado del entorno de ejecución.",
  "runtime.staleSuffix":
    "La instantánea mostrada del entorno de ejecución puede estar desactualizada.",
  "runtime.loading": "Cargando el estado del entorno de ejecución…",
  "runtime.tabs.label": "Secciones del entorno de ejecución",
  "runtime.tabs.overview": "Resumen",
  "runtime.tabs.sessions": "Sesiones",
  "runtime.tabs.modelCalls": "Llamadas a modelos",
  "runtime.tabs.diagnostics": "Diagnóstico",
  "runtime.metrics.summaryAria": "Resumen del entorno de ejecución",
  "runtime.metrics.tokens.label": "Tokens medidos",
  "runtime.metrics.tokens.detail":
    "Sesiones con uso conocido más las últimas 200 llamadas a modelos; no es un total (sesiones: {sessions}, llamadas: {calls})",
  "runtime.metrics.completed.label": "Sesiones completadas",
  "runtime.metrics.completed.detail": "De {total} sesiones registradas",
  "runtime.metrics.unresolved.label": "Llamadas sin resolver",
  "runtime.metrics.unresolved.detail": "Reservas de Core AMBIGUOUS o UNKNOWN",
  "runtime.metrics.openSessions.label": "Sesiones abiertas",
  "runtime.metrics.openSessions.detail":
    "Sesiones registradas: {total}; INTENT, ACTIVE, cancelación o huérfanas",
  "runtime.metrics.unmeasured.label": "Sesiones sin medición",
  "runtime.metrics.unmeasured.detail": "Excluidas de los tokens medidos",
  "runtime.metrics.telemetry.label": "Telemetría",
  "runtime.metrics.telemetry.detail": "cursor {cursor} · {pending} pendientes",
  "runtime.availability.title": "Disponibilidad de servicios",
  "runtime.availability.hint": "Solo se muestran hechos respaldados por Core",
  "runtime.availability.core": "Core",
  "runtime.availability.workers": "Trabajadores registrados",
  "runtime.availability.sessions": "Sesiones de proveedor",
  "runtime.availability.modelCalls": "Llamadas a modelos recientes",
  "runtime.availability.sampled": "Muestreadas: {count}",
  "runtime.availability.completedSessions": "Sesiones completadas",
  "runtime.availability.boundaryNote":
    "La API actual de Core no expone el estado del Supervisor ni del entorno de ejecución anidado. Office no infiere su salud a partir de un registro ausente, una vista desconectada o el estado de un proceso de Compose.",
  "runtime.states.title": "Estados de sesión",
  "runtime.states.inspect": "Inspeccionar sesiones",
  "runtime.states.emptyTitle": "No hay sesiones de proveedor",
  "runtime.states.emptyDescription":
    "Core no tiene registrada ninguna sesión de proveedor.",
  "runtime.workers.title": "Trabajadores registrados",
  "runtime.workers.hint":
    "El registro no es un latido ni un certificado de salud",
  "runtime.workers.emptyTitle": "No hay trabajadores registrados",
  "runtime.workers.emptyDescription":
    "Un Worker aparece después de registrarse; esto no demuestra que esté en línea.",
  "runtime.workers.table.label": "Trabajadores registrados",
  "runtime.workers.table.worker": "Trabajador",
  "runtime.workers.table.lastRegistration": "Último registro de credencial",
  "runtime.unresolved.title": "Reservas sin resolver",
  "runtime.unresolved.open": "Abrir llamadas a modelos",
  "runtime.unresolved.emptyTitle": "No hay llamadas a modelos sin resolver",
  "runtime.unresolved.emptyDescription":
    "No hay ninguna reserva de Core AMBIGUOUS o UNKNOWN registrada.",
  "runtime.sessions.title": "Sesiones de proveedor (mostradas: {count})",
  "runtime.sessions.hint":
    "Los recibos de limpieza son evidencia registrada, no prueba de aislamiento",
  "runtime.filters.state": "Estado",
  "runtime.filters.usage": "Uso",
  "runtime.filters.cleanup": "Limpieza",
  "runtime.filters.workerOrRoute": "Trabajador o ruta",
  "runtime.filters.workerOrRoutePlaceholder":
    "Filtrar por trabajador, proveedor o modelo",
  "runtime.filters.allStates": "Todos los estados",
  "runtime.filters.allUsage": "Todo el uso",
  "runtime.filters.measured": "Medido",
  "runtime.filters.unmeasured": "Sin medición",
  "runtime.filters.allCleanup": "Todos los estados de limpieza",
  "runtime.filters.receiptRecorded": "Recibo registrado",
  "runtime.filters.noReceipt": "Sin recibo",
  "runtime.sessions.emptyTitle": "No hay sesiones coincidentes",
  "runtime.sessions.emptyDescription":
    "Ajusta los filtros; no se infiere ningún estado para los registros ocultos.",
  "runtime.calls.title":
    "Llamadas a modelos propiedad de Core (mostradas: {count})",
  "runtime.calls.hint":
    "Las llamadas recientes se muestrean hasta 200; las llamadas sin resolver usan el libro completo",
  "runtime.filters.role": "Rol",
  "runtime.filters.allRoles": "Todos los roles",
  "runtime.filters.roleLead": "Lead",
  "runtime.filters.roleEvaluation": "Evaluación",
  "runtime.calls.emptyTitle": "No hay llamadas a modelos coincidentes",
  "runtime.calls.emptyDescription":
    "Ajusta los filtros; la muestra de llamadas recientes nunca oculta reservas sin resolver.",
  "runtime.calls.table.label": "Llamadas a modelos",
  "runtime.calls.table.reservation": "Reserva",
  "runtime.calls.table.roleScope": "Rol / ámbito",
  "runtime.calls.table.route": "Ruta",
  "runtime.calls.table.state": "Estado",
  "runtime.calls.table.usage": "Uso",
  "runtime.calls.table.updated": "Actualizada",
  "runtime.calls.scope": "ámbito",
  "runtime.calls.tokens": "{tokens} tokens",
  "runtime.calls.unresolvedTitle": "Reservas sin resolver ({count})",
  "runtime.calls.unresolvedHint":
    "La liberación es explícita y auditada por Core; no es automática",
  "runtime.telemetry.title": "Exportación de telemetría",
  "runtime.telemetry.enabled": "Habilitada",
  "runtime.telemetry.disabled": "Deshabilitada",
  "runtime.telemetry.emptyTitle": "No hay estado de observabilidad",
  "runtime.telemetry.emptyDescription":
    "Core no devolvió el estado de telemetría.",
  "runtime.telemetry.cursor": "Cursor",
  "runtime.telemetry.exported": "Exportados",
  "runtime.telemetry.pending": "Pendientes",
  "runtime.telemetry.droppedHints": "Indicadores descartados",
  "runtime.telemetry.failedAttempts": "Intentos fallidos",
  "runtime.telemetry.note":
    "Un fallo del exportador es degradación de la telemetría, no estado autoritativo de Factory.",
  "runtime.toolGateway.title": "Gateway de herramientas MCP",
  "runtime.toolGateway.loading": "Cargando el estado del gateway…",
  "runtime.toolGateway.disabledTitle": "El gateway MCP no está configurado",
  "runtime.toolGateway.disabledDescription":
    "Configura FACTORY_TOOL_GATEWAY_CONFIG en el despliegue de Core para habilitar herramientas MCP mediadas. Los agentes no pueden conectarse directamente a servidores MCP.",
  "runtime.toolGateway.servers": "Servidores",
  "runtime.toolGateway.tools": "Herramientas autorizadas",
  "runtime.toolGateway.rate": "Límite de frecuencia",
  "runtime.toolGateway.callsPerMinute":
    "{count} llamadas/min por rol y herramienta",
  "runtime.toolGateway.catalogTitle": "Catálogo y política de solo lectura",
  "runtime.toolGateway.catalogLabel": "Catálogo del gateway MCP",
  "runtime.toolGateway.catalogEmpty":
    "Ninguna herramienta mediada está disponible para este rol.",
  "runtime.toolGateway.tool": "Herramienta",
  "runtime.toolGateway.policy": "Política",
  "runtime.toolGateway.readOnly": "Solo lectura",
  "runtime.toolGateway.mutating": "Mutable",
  "runtime.toolGateway.recentTitle": "Llamadas recientes",
  "runtime.toolGateway.recentEmpty":
    "Todavía no se ha registrado ninguna llamada MCP mediada.",
  "runtime.toolGateway.recentLabel": "Llamadas recientes al gateway MCP",
  "runtime.toolGateway.time": "Fecha",
  "runtime.toolGateway.decision": "Decisión",
  "runtime.toolGateway.latency": "Latencia",
  "runtime.toolGateway.bytes": "Bytes",
  "runtime.toolGateway.allowed": "Permitida",
  "runtime.toolGateway.denied": "Denegada",
  "runtime.toolGateway.note":
    "Cada llamada se filtra por el catálogo de roles de Core y se persiste con un digest de argumentos. Los endpoints, credenciales y argumentos crudos nunca se muestran.",
  "runtime.policy.title": "Política del entorno de ejecución",
  "runtime.policy.openSettings": "Abrir configuración",
  "runtime.policy.modelReceipts":
    "Las llamadas al modelo revisor están habilitadas.",
  "runtime.policy.deterministicReceipts": "Solo recibos DETERMINISTIC",
  "runtime.policy.updated": "Actualizado",
  "runtime.policy.empty":
    "No se devolvió la configuración del entorno de ejecución.",
  "runtime.policy.note":
    "Las credenciales de proveedores nunca se muestran aquí. Configúralas en Configuración.",
  "runtime.boundaries.title": "Límites de los servicios",
  "runtime.boundaries.hint":
    "No todos los componentes del entorno de ejecución exponen estado",
  "runtime.boundaries.core": "Core",
  "runtime.boundaries.coreVersion": "versión {version}",
  "runtime.boundaries.workers": "Trabajadores",
  "runtime.boundaries.workersDetail":
    "Registrados: {count}; solo el registro de credencial, no un latido",
  "runtime.boundaries.supervisor": "Supervisor",
  "runtime.boundaries.nestedRuntime": "Entorno de ejecución anidado de Podman",
  "runtime.boundaries.broker": "Broker",
  "runtime.boundaries.notExposed": "No expuesto por la API actual de Core",
  "runtime.boundaries.note":
    "Los registros de Compose siguen siendo la fuente de diagnóstico para los componentes sin proyección en Core. Office no infiere detenido, saludable o limpio a partir de un registro ausente en el navegador.",

  "sessions.table.label": "Sesiones de proveedor",
  "sessions.table.session": "Sesión",
  "sessions.table.attempt": "Intento",
  "sessions.table.route": "Trabajador / ruta",
  "sessions.table.state": "Estado",
  "sessions.table.usage": "Uso",
  "sessions.table.cleanup": "Limpieza",
  "sessions.table.updated": "Actualizada",
  "sessions.generation": "generación {generation}",
  "sessions.usage.inputOutput": "{input} entrada / {output} salida",
  "sessions.usage.total": "{tokens} tokens · {cost}",
  "sessions.cleanup.recordedWithheld": "registrado (recibo retenido)",
  "sessions.cleanup.missing": "sin recibo de limpieza",
  "sessions.cleanup.unrecognized": "recibo de limpieza no reconocido",
  "sessions.cleanup.notRecorded": "aún sin registrar",
  "sessions.emptyTitle": "No hay sesiones de proveedor",
  "sessions.emptyDescription":
    "No hay ninguna sesión de proveedor registrada para este ámbito.",

  "modelResolution.operator": "Operador",
  "modelResolution.reason": "Motivo de liberación",
  "modelResolution.reasonPlaceholder": "¿Por qué liberas esta reserva?",
  "modelResolution.release": "Liberar reserva",
  "modelResolution.releasing": "Liberando…",
  "modelResolution.reasonRequired": "Se requiere un motivo.",
  "modelResolution.error": "No se pudo liberar la reserva del modelo.",
  "modelResolution.refreshError":
    "La reserva se liberó, pero falló la actualización. Recarga para confirmar.",
  "overview.title": "Resumen",
  "overview.description":
    "Estado operativo a partir de registros duraderos de Core. Los valores desconocidos y no medidos se muestran como tales.",
  "overview.meta.coreSnapshot": "Instantánea de Core {date}",
  "overview.meta.workers": "Trabajadores registrados: {count}",
  "overview.actions.openAgents": "Abrir Oficina de agentes",
  "overview.actions.openDecisions": "Abrir Bandeja de decisiones",
  "overview.actions.runtime": "Entorno de ejecución",
  "overview.error.load": "No se pudo cargar el resumen de Core.",
  "overview.loading": "Cargando resumen de Core…",
  "overview.summary.aria": "Resumen operativo",
  "overview.metric.authorizedCampaigns": "Campañas autorizadas",
  "overview.metric.authorizedCampaignsDetail":
    "{count} en espera de autorización",
  "overview.metric.runningAgents": "Agentes en ejecución",
  "overview.metric.runningAgentsDetail": "{count} sesiones sin resolver",
  "overview.metric.runningAgentsDetailOne": "1 sesión sin resolver",
  "overview.metric.pendingDecisions": "Decisiones pendientes",
  "overview.metric.pendingDecisionsDetail":
    "Elementos accionables respaldados por Core",
  "overview.metric.blockedSignals": "Señales bloqueadas",
  "overview.metric.blockedSignalsDetail":
    "Acciones, Ejecuciones, Campañas o Puertas",
  "overview.metric.acceptedCandidates": "Candidatos aceptados",
  "overview.footnote.telemetry":
    "Los tokens, tiempos, reintentos y costes de suscripción son telemetría, no topes de productividad. Las cifras no son una factura.",

  "overview.metric.acceptedDetail": "{count} registrados",
  "overview.metric.measuredTokensLabel": "Tokens medidos",
  "overview.metric.measuredTokensDetail": "Sesiones sin medición: {unmeasured}",
  "overview.metric.open": "Abrir",
  "overview.metric.openAria": "Abrir {label}",
  "overview.gate.title": "Resultados de la Puerta de calidad",
  "overview.gate.all": "Todos los candidatos",
  "overview.gate.emptyTitle": "Sin decisiones de Puerta",
  "overview.gate.emptyDescription":
    "Un candidato aparece aquí después de registrar la evidencia independiente del verificador y del revisor.",
  "overview.facts.unmeasuredSessions": "Sesiones no medidas",
  "overview.facts.unmeasuredModelCalls": "Llamadas a modelo no medidas",
  "overview.facts.core": "Core",
  "overview.decisions.title": "Bandeja de decisiones",
  "overview.decisions.open": "Abrir Bandeja",
  "overview.decisions.emptyTitle": "No hay decisiones en espera",
  "overview.decisions.emptyDescription":
    "Las nuevas aprobaciones o intervenciones aparecen aquí cuando Core las registra.",
  "overview.accepted.title": "Candidatos aceptados recientes",
  "overview.accepted.campaigns": "Campañas",
  "overview.accepted.emptyTitle": "No hay candidatos aceptados",
  "overview.accepted.emptyDescription":
    "La aceptación solo se muestra cuando Core registra una Puerta de calidad ACCEPTED.",
  "overview.runtime.title": "Salud del entorno de ejecución",
  "overview.runtime.inspect": "Inspeccionar entorno",
  "overview.runtime.activeAgents": "Agentes activos",
  "overview.runtime.unresolvedSessions": "Sesiones sin resolver",
  "overview.runtime.unresolvedModelCalls": "Llamadas a modelo sin resolver",
  "overview.runtime.telemetry": "Exportación de telemetría",
  "overview.recentEvents.title": "Eventos recientes",
  "overview.recentEvents.shown": "{count} mostrados",
  "overview.recentEvents.emptyTitle": "Sin eventos",
  "overview.recentEvents.emptyDescription":
    "Core registra un evento cuando cambia el estado de Proyecto, Acción, Ejecución o calidad.",

  "delegations.title": "Delegaciones",
  "delegations.description":
    "Evidencia de solo lectura de delegaciones V1. El trabajo nuevo usa el perfil de ejecución congelado y el alcance validado por Core propuesto por el planificador/supervisor.",
  "delegations.error.load": "No se pudieron cargar las delegaciones.",
  "delegations.error.create": "No se pudo crear la delegación.",
  "delegations.error.revoke": "No se pudo revocar.",
  "delegations.validation.project": "Selecciona un Proyecto.",
  "delegations.validation.paths": "Se requiere al menos una ruta.",
  "delegations.form.title": "Nueva delegación",
  "delegations.form.project": "Proyecto",
  "delegations.form.id": "ID de delegación (vacío para generar)",
  "delegations.form.idPlaceholder": "se genera si queda vacío",
  "delegations.form.provider": "Proveedor",
  "delegations.form.model": "Modelo",
  "delegations.form.mode": "Modo",
  "delegations.form.paths": "Rutas permitidas (separadas por comas)",
  "delegations.form.limits":
    "Evidencia histórica de delegaciones V1. El trabajo nuevo usa el perfil de ejecución congelado y el alcance propuesto por el agente.",
  "delegations.form.creating": "Creando…",
  "delegations.form.create": "Crear delegación",
  "delegations.notice.created":
    "Delegación {id} creada con revisión {revision}.",
  "delegations.notice.revoked": "Delegación {id} revocada.",
  "delegations.confirm.revoke": "¿Revocar la delegación {id}?",
  "delegations.list.title": "Delegaciones ({count})",
  "delegations.list.empty": "No hay delegaciones.",
  "delegations.table.id": "ID",
  "delegations.table.project": "Proyecto",
  "delegations.table.route": "Ruta",
  "delegations.table.paths": "Rutas",
  "delegations.table.state": "Estado",
  "delegations.table.usage": "Uso",
  "delegations.table.expires": "Caduca",
  "delegations.table.actions": "Acciones",
  "delegations.table.autonomous": "autónoma",
  "delegations.table.revoke": "Revocar",
  "delegations.table.usageValue":
    "{requests} sol · {sessions} ses · {attempts} int",

  "campaignPulse.aria": "Pulso de la campaña",
  "campaignPulse.progress": "Progreso general",
  "campaignPulse.completed": "{done} de {total} completados",
  "campaignPulse.notStarted": "Sin comenzar",
  "campaignPulse.agents": "Agentes",
  "campaignPulse.agent.lead": "Lead",
  "campaignPulse.agent.leadDetail": "Coordinando tareas",
  "campaignPulse.agent.assessor": "Asesor",
  "campaignPulse.agent.assessorDetail": "Analizando contexto",
  "campaignPulse.agent.implementer": "Implementador",
  "campaignPulse.agent.implementerDetail": "Implementando cambios",
  "campaignPulse.agent.reviewer": "Revisor",
  "campaignPulse.agent.reviewerDetail": "Revisión independiente",
  "campaignPulse.agent.verifier": "Verificador",
  "campaignPulse.agent.verifierDetail": "Ejecutando pruebas",
  "campaignPulse.gate": "Puerta de calidad",
  "campaignPulse.decided": "decidida {date}",
  "campaignPulse.gatePending": "Aún no hay una decisión de puerta registrada.",
  "campaignPulse.activity": "Actividad reciente",
  "campaignPulse.noActivity": "No hay actividad registrada en esta campaña.",
  "campaignDetail.subtitle":
    "Campaña {id} · plan, agentes, cambios y evidencia",
  "campaignDetail.subtitleSimplified":
    "Plan, ejecución, evidencia y Puerta de esta Campaña.",
  "campaignDetail.title": "Campaña {id}",
  "campaignDetail.descriptionFallback":
    "El objetivo congelado de la Acción no está disponible.",
  "campaignDetail.loading": "Cargando Campaña…",
  "campaignDetail.error.load": "No se pudo cargar la Campaña.",
  "campaignDetail.error.refresh":
    "No se pudo actualizar la Campaña tras la cancelación.",
  "campaignDetail.error.stale":
    "La instantánea mostrada puede estar desactualizada.",
  "campaignDetail.pending": "pendiente",
  "campaignDetail.back": "Volver a Campañas",
  "campaignDetail.notice.cancelled":
    "La Campaña {id} está {status}. Core registra la cancelación; la terminación del proveedor puede quedar sin confirmar.",
  "campaignDetail.meta.action": "Acción",
  "campaignDetail.meta.authorizationMissing": "Autorización no registrada",
  "campaignDetail.meta.latestGate": "Última Puerta:",
  "campaignDetail.meta.fetched": "Obtenido {date}",
  "campaignDetail.summary.title": "Panorama operativo",
  "campaignDetail.summary.noAttention":
    "No hay señales de atención del operador registradas",
  "campaignDetail.summary.attention": "{count} señales de atención",
  "campaignDetail.summary.attentionOne": "1 señal de atención",
  "campaignDetail.summary.project": "Proyecto",
  "campaignDetail.summary.action": "Acción",
  "campaignDetail.summary.frozenPlan": "Plan congelado",
  "campaignDetail.summary.frozen": "Congelado",
  "campaignDetail.summary.candidateReady": "Candidato listo",
  "campaignDetail.summary.authorization": "Autorización",
  "campaignDetail.summary.latestRun": "Última Ejecución",
  "campaignDetail.summary.latestAttempt": "Último Intento",
  "campaignDetail.summary.latestCandidate": "Último Candidato",
  "campaignDetail.summary.latestGate": "Última Puerta",
  "campaignDetail.summary.notRecorded": "no registrado",
  "campaignDetail.summary.none": "ninguno",
  "campaignDetail.tabs.label": "Secciones de la Campaña",
  "campaignDetail.tabs.overview": "Resumen",
  "campaignDetail.tabs.workgraph": "WorkGraph",
  "campaignDetail.tabs.execution": "Ejecución",
  "campaignDetail.tabs.candidates": "Candidatos",
  "campaignDetail.tabs.evidence": "Evidencia",
  "campaignDetail.tabs.gate": "Puerta de calidad",
  "campaignDetail.tabs.agentRuntime": "Runtime de agentes",
  "campaignDetail.tabs.budget": "Uso y autorización",
  "campaignDetail.tabs.events": "Eventos",
  "campaignDetail.attention.authorization": "La Campaña espera autorización",
  "campaignDetail.attention.leadBlocked": "La solicitud de Lead está BLOCKED",
  "campaignDetail.attention.leadFailed": "La solicitud de Lead está FAILED",
  "campaignDetail.attention.runFailed": "Una Ejecución falló o fue rechazada",
  "campaignDetail.attention.gateReview":
    "Al menos una Puerta de calidad requiere revisión",
  "campaignDetail.attention.sessionCleanup":
    "La limpieza de sesiones del proveedor no se ha resuelto",
  "campaignDetail.attention.termination":
    "La terminación del proveedor no está confirmada",
  "campaignDetail.attention.overBudget":
    "El uso medido supera la autorización para {items}",
  "campaignDetail.waitingCandidate": "en espera de un Candidato",
  "campaignDetail.receiptsRecorded": "{recorded}/{total} registrados{detail}",
  "campaignDetail.gatesDecided": "{decided}/{total} decididas{detail}",
  "campaignDetail.executionMode.fixture":
    "FIXTURE (determinista, sin proveedor)",
  "campaignDetail.executionMode.trustedLocal":
    "TRUSTED_LOCAL_PROVIDER (sin aislamiento)",
  "campaignDetail.workflow.stage.project": "Proyecto",
  "campaignDetail.workflow.stage.action": "Acción",
  "campaignDetail.workflow.stage.lead": "Solicitud de Lead",
  "campaignDetail.workflow.stage.assessment": "Evaluación",
  "campaignDetail.workflow.stage.plan": "Plan",
  "campaignDetail.workflow.stage.campaign": "Campaña",
  "campaignDetail.workflow.stage.workgraph": "WorkGraph",
  "campaignDetail.workflow.stage.runs": "Ejecuciones",
  "campaignDetail.workflow.stage.attempts": "Intentos",
  "campaignDetail.workflow.stage.candidates": "Candidatos",
  "campaignDetail.workflow.stage.verifier": "Verificador",
  "campaignDetail.workflow.stage.reviewer": "Revisor",
  "campaignDetail.workflow.stage.gate": "Puerta de calidad",
  "campaignDetail.workflow.notLinked": "sin vincular",
  "campaignDetail.workflow.notFound": "no encontrado",
  "campaignDetail.workflow.notFrozen": "no congelado",
  "campaignDetail.workflow.missing": "faltante",
  "campaignDetail.workflow.projectMissing": "sin Proyecto para esta Acción",
  "campaignDetail.workflow.actionState": "{status} · riesgo {risk}",
  "campaignDetail.workflow.actionMissing": "Core no devolvió la Acción",
  "campaignDetail.workflow.leadMissing":
    "sin solicitud de Lead para esta Campaña",
  "campaignDetail.workflow.assessmentState": "mecanismo {mechanism} · {date}",
  "campaignDetail.workflow.assessmentMissing": "sin evaluación registrada",
  "campaignDetail.workflow.planState": "congelado · config {hash}",
  "campaignDetail.workflow.planMissing": "sin plan congelado registrado",
  "campaignDetail.workflow.unitOne": "{count} unidad",
  "campaignDetail.workflow.units": "{count} unidades",
  "campaignDetail.workflow.noneRecorded": "ninguno registrado",
  "campaignDetail.workflow.gatePendingOne": "{count} puerta pendiente",
  "campaignDetail.workflow.gatesPending": "{count} puertas pendientes",
  "campaignDetail.workflow.verifierState":
    "evidencia tal como la registra Core",
  "campaignDetail.workflow.reviewerState":
    "los recibos faltantes siguen pendientes",
  "campaignDetail.workflow.gateState":
    "decisión determinista propiedad de Core",
  "campaignDetail.overview.lifecycleTitle": "Proyección del ciclo de vida",
  "campaignDetail.overview.lifecycleHint":
    "La autorización de la Campaña, la ejecución de la Ejecución y la aceptación de la Puerta siguen separadas",
  "campaignDetail.overview.stage": "Etapa",
  "campaignDetail.overview.reference": "Referencia",
  "campaignDetail.overview.coreState": "Estado en Core",
  "campaignDetail.overview.leadModelCalls": "Llamadas a modelo de Lead",
  "campaignDetail.overview.leadModelCall":
    "{route} · reserva {reservation} · {state} · {usage}",
  "campaignDetail.overview.callUsage":
    "{input} entrada / {output} salida / {total} total / {cost}",
  "campaignDetail.overview.usageUnmeasured": "uso UNMEASURED",
  "campaignDetail.workgraph.titleOne": "WorkGraph ({count} unidad)",
  "campaignDetail.workgraph.title": "WorkGraph ({count} unidades)",
  "campaignDetail.execution.title": "Ejecuciones e intentos",
  "campaignDetail.execution.noRunsTitle": "Sin Ejecuciones",
  "campaignDetail.execution.noRunsDescription":
    "Esta Campaña no ha encolado ninguna Ejecución.",
  "campaignDetail.execution.table.run": "Ejecución",
  "campaignDetail.execution.table.status": "Estado",
  "campaignDetail.execution.table.attempts": "Intentos",
  "campaignDetail.execution.attemptsTitle": "Intentos ({count})",
  "campaignDetail.execution.noAttempts": "Sin Intentos.",
  "campaignDetail.execution.table.attempt": "Intento",
  "campaignDetail.execution.table.created": "Creado",
  "campaignDetail.execution.sessionsTitle": "Sesiones de participantes",
  "campaignDetail.execution.sessionsHint":
    "La limpieza es evidencia registrada por el Trabajador, no un certificado de aislamiento",
  "campaignDetail.execution.sessionsEmptyTitle": "Sin sesiones de proveedor",
  "campaignDetail.execution.sessionsEmptyDescription":
    "No hay ninguna sesión de proveedor registrada para los Intentos de esta Campaña.",
  "campaignDetail.candidates.emptyTitle": "Sin candidatos",
  "campaignDetail.candidates.emptyDescription":
    "Una Puerta no puede existir antes de que haya un Candidato y ambos recibos independientes.",
  "campaignDetail.candidateHeading": "Candidato {id}",
  "campaignDetail.candidates.gatePending": "GATE PENDING",
  "campaignDetail.candidates.viewEvidence": "Ver evidencia",
  "campaignDetail.candidates.viewGate": "Ver Puerta",
  "campaignDetail.evidence.emptyTitle": "Sin evidencia",
  "campaignDetail.evidence.emptyDescription":
    "Los recibos del Verificador y del Revisor aparecen después de registrar un Candidato.",
  "campaignDetail.evidence.independent":
    "El Verificador y el Revisor son independientes",
  "campaignDetail.evidence.reviewFindings": "Hallazgos de revisión",
  "campaignDetail.gate.emptyTitle": "Sin decisiones de Puerta",
  "campaignDetail.gate.emptyDescription":
    "Una decisión de Puerta requiere un Candidato y ambos recibos independientes.",
  "campaignDetail.budget.title": "Autorización y uso observado",
  "campaignDetail.budget.hint":
    "El uso observado y la supervisión de progreso son telemetría; los topes V1 son evidencia histórica",
  "campaignDetail.budget.actor": "actor {actor}",
  "campaignDetail.budget.execution": "Ejecución",
  "campaignDetail.budget.route": "Ruta",
  "campaignDetail.budget.modeNotSet": "modo no establecido",
  "campaignDetail.budget.fixtureRoute":
    "{provider}/{model} ({mode}; ruta del plan congelado, no ejecutada)",
  "campaignDetail.budget.fixtureNoProvider":
    "ejecución fixture (sin ruta de proveedor)",
  "campaignDetail.budget.providerRoute": "{provider}/{model} ({mode})",
  "campaignDetail.budget.providerNoRoute":
    "ejecución de proveedor sin ruta registrada",
  "campaignDetail.budget.delegation": "Delegación",
  "campaignDetail.budget.authorizedPaths": "Rutas autorizadas",
  "campaignDetail.budget.allowedTools": "Herramientas permitidas",
  "campaignDetail.budget.schemaVersion": "Versión de esquema",
  "campaignDetail.budget.policyId": "Política",
  "campaignDetail.budget.monetaryEnvelope": "Envolvente monetaria",
  "campaignDetail.budget.scopeHash": "Hash del alcance",
  "campaignDetail.budget.observedAttempts": "{count} observados",
  "campaignDetail.budget.observedSessions": "{count} observadas",
  "campaignDetail.budget.turnRecordsObserved":
    "{count} registros con id de turno",
  "campaignDetail.budget.tokensMeasured": "{count} medidos",
  "campaignDetail.budget.costMeasured": "{amount} medido",
  "campaignDetail.budget.operationsAria": "Límites técnicos de operación V2",
  "campaignDetail.budget.operationsTitle": "Límites técnicos de operación (V2)",
  "campaignDetail.budget.modelRequestTimeout":
    "Tiempo máximo de solicitud de modelo",
  "campaignDetail.budget.toolCallTimeout":
    "Tiempo máximo de llamada a herramienta",
  "campaignDetail.budget.maxRequestBytes": "Bytes máximos de solicitud",
  "campaignDetail.budget.maxResponseBytes": "Bytes máximos de respuesta",
  "campaignDetail.budget.maxGenerationTokens": "Tokens máximos de generación",
  "campaignDetail.budget.maxInFlight": "Operaciones simultáneas máximas",
  "campaignDetail.budget.progressTitle": "Supervisión del progreso",
  "campaignDetail.budget.diagnoseAfter":
    "Diagnosticar tras puntos de control estancados",
  "campaignDetail.budget.escalateAfter":
    "Escalar tras replanteamientos fallidos",
  "campaignDetail.budget.autonomyTitle": "Reparación autónoma",
  "campaignDetail.budget.autonomyEnabled": "Activada",
  "campaignDetail.budget.autonomyDisabled": "Desactivada",
  "campaignDetail.budget.autonomyR0": "R0: {points} puntos / {cycles} ciclos",
  "campaignDetail.budget.autonomyR1": "R1: {points} puntos / {cycles} ciclos",
  "campaignDetail.budget.observationTimeout": "Tiempo máximo de observación",
  "campaignDetail.budget.seconds": "{count} s",
  "campaignDetail.budget.bytes": "{count} bytes",
  "campaignDetail.budget.legacyAria": "Evidencia histórica de topes V1",
  "campaignDetail.budget.legacyTitle": "Evidencia histórica de topes V1",
  "campaignDetail.budget.legacyHint":
    "Estos campos son procedencia histórica de una autorización V1. La política de ejecución V2 no los aplica y Office no puede ampliarlos.",
  "campaignDetail.budget.legacyTurns": "Máximo de turnos (V1)",
  "campaignDetail.budget.legacyInputTokens": "Tokens máximos de entrada (V1)",
  "campaignDetail.budget.legacyOutputTokens": "Tokens máximos de salida (V1)",
  "campaignDetail.budget.legacyCost": "Coste máximo (V1)",
  "campaignDetail.budget.missingPolicy":
    "Esta autorización V2 no contiene su política de ejecución. Los datos de Core están incompletos; Office no inventará límites de operación.",
  "campaignDetail.budget.attempts": "Intentos",
  "campaignDetail.budget.sessions": "Sesiones",
  "campaignDetail.budget.observedAuthorized":
    "{observed} observados / {authorized} autorizados",
  "campaignDetail.budget.turnRecords": "Registros de turno",
  "campaignDetail.budget.turnRecordsValue":
    "{count} con id de turno / {authorized} autorizados",
  "campaignDetail.budget.inputTokens": "Tokens de entrada",
  "campaignDetail.budget.outputTokens": "Tokens de salida",
  "campaignDetail.budget.tokensValue":
    "{measured} medidos / {authorized} autorizados",
  "campaignDetail.budget.cost": "Coste",
  "campaignDetail.budget.costValue":
    "{measured} medido / {authorized} autorizado",
  "campaignDetail.budget.unmeasuredSessions": "Sesiones no medidas",
  "campaignDetail.budget.unmeasuredOf": "{count} de {total}",
  "campaignDetail.budget.unmeasuredBound": "Límite no medido de sesiones",
  "campaignDetail.budget.unmeasuredBoundValue":
    "{amount} techo de sesiones observadas, no gasto observado",
  "campaignDetail.budget.deadline": "Fecha límite",
  "campaignDetail.budget.note":
    "Los totales medidos excluyen sesiones con uso desconocido. Las sesiones no medidas aportan un importe de reserva acotado, nunca un total observado de tokens o coste. Las observaciones de tokens, tiempo, reintentos y coste de suscripción son telemetría, no topes de productividad. Son registros de Core, no una factura.",
  "campaignDetail.budget.overBudget":
    "El uso medido supera la autorización registrada para {items}.",
  "campaignDetail.budget.noAuthorization":
    "No hay autorización de Campaña registrada, por lo que no hay presupuesto de ejecución vigente.",
  "campaignDetail.budget.leadReservationsTitle":
    "Reservas de llamadas a modelo de Lead",
  "campaignDetail.budget.leadReservationsHint":
    "Las llamadas sin resolver se resuelven en el Entorno de ejecución o en la Bandeja de decisiones",
  "campaignDetail.budget.noLeadCallsTitle": "Sin llamadas a modelo de Lead",
  "campaignDetail.budget.noLeadCallsDescription":
    "No hay ninguna reserva de llamada a modelo registrada para esta solicitud de Lead.",
  "campaignDetail.budget.table.reservation": "Reserva",
  "campaignDetail.budget.table.role": "Rol",
  "campaignDetail.budget.table.route": "Ruta",
  "campaignDetail.budget.table.state": "Estado",
  "campaignDetail.budget.table.usage": "Uso",
  "campaignDetail.budget.table.updated": "Actualizada",
  "campaignDetail.budget.callUsage": "{tokens} tokens / {cost}",
  "campaignDetail.events.cancelTitle": "Cancelación y recuperación",
  "campaignDetail.events.campaignState": "Estado de la Campaña:",
  "campaignDetail.events.noCancel":
    "No hay ningún evento campaign.cancelled registrado.",
  "campaignDetail.events.leadBlocked":
    "La solicitud de Lead {id} está BLOCKED: {reason}",
  "campaignDetail.events.leadFailed":
    "La solicitud de Lead {id} está FAILED: {reason}",
  "campaignDetail.events.noFailureReason": "sin motivo de fallo registrado",
  "campaignDetail.events.summary":
    "Sesiones de proveedor sin resolver: {unresolved} · solicitudes de cancelación sin recibo de limpieza: {unconfirmed}.",
  "campaignDetail.events.terminationWarning":
    "La terminación del proveedor externo no está confirmada para {ids}. Core registra la solicitud, no la prueba de que el proveedor se detuvo.",
  "campaignDetail.events.noUnresolved":
    "No hay sesiones de proveedor sin resolver registradas para esta Campaña.",
  "campaignDetail.events.title": "Eventos",
  "campaignDetail.events.count": "Eventos de Core: {count}",
  "campaignDetail.events.emptyTitle": "Sin eventos de Campaña",
  "campaignDetail.events.emptyDescription":
    "Core registra un evento cuando cambia la Campaña o el trabajo relacionado.",

  "workgraph.emptyTitle": "Sin unidades de WorkGraph",
  "workgraph.emptyDescription":
    "Esta Campaña no tiene ninguna unidad de WorkGraph registrada. Core no sintetiza un plan en el navegador.",
  "workgraph.stale":
    "La proyección de la Campaña está desactualizada. El grafo siguiente es la última instantánea autoritativa; no implica que la ejecución se haya detenido.",
  "workgraph.heading": "Grafo de dependencias ({count} unidades)",
  "workgraph.headingOne": "Grafo de dependencias ({count} unidad)",
  "workgraph.headingHint":
    "La posición de izquierda a derecha es la profundidad de dependencia derivada, no el progreso de planificación ni la hora de finalización.",
  "workgraph.edges": "{count} aristas de dependencia registradas",
  "workgraph.edgesOne": "{count} arista de dependencia registrada",
  "workgraph.issuesTitle": "Inconsistencias del grafo",
  "workgraph.issuesHint":
    "Los datos se muestran tal como se registraron. La tabla siguiente sigue siendo la alternativa autoritativa accesible.",
  "workgraph.selectedMissing":
    "La unidad de trabajo seleccionada no forma parte de la proyección de esta Campaña. La URL se conserva y no se seleccionó ningún nodo.",
  "workgraph.canvasAria": "Vista visual de dependencias de WorkGraph",
  "workgraph.nodeAria":
    "Unidad de trabajo {unit}, estado registrado {status}, presentación {presentation}, {count} dependencias",
  "workgraph.node.after": "después de {units}",
  "workgraph.node.noDependencies": "sin dependencias",
  "workgraph.node.candidateGate": "candidato {candidate} · puerta {gate}",
  "workgraph.node.candidatePending": "candidato {candidate} · puerta pendiente",
  "workgraph.node.noCandidate": "sin candidato registrado",
  "workgraph.scrollNote":
    "El lienzo se desplaza horizontalmente cuando es necesario. Cada nodo es un objetivo de foco del teclado; las flechas se mueven entre nodos y Enter o Espacio selecciona.",
  "workgraph.table.title": "Tabla de WorkGraph (alternativa accesible)",
  "workgraph.table.hint":
    "Secuencia congelada exacta, dependencias e identidad de ejecución registrada.",
  "workgraph.table.unit": "Unidad",
  "workgraph.table.recordedStatus": "Estado registrado",
  "workgraph.table.dependencyState": "Estado de dependencia",
  "workgraph.table.dependsOn": "Depende de",
  "workgraph.table.runAttempt": "Ejecución / Intento",
  "workgraph.table.candidate": "Candidato",
  "workgraph.table.gate": "Puerta",
  "workgraph.table.updated": "Actualizada",
  "workgraph.table.inspect": "Inspeccionar",
  "workgraph.table.task": "tarea",
  "workgraph.none": "ninguna",
  "workgraph.selectedInconsistent":
    "La unidad de trabajo seleccionada tiene un registro de dependencia inconsistente.",
  "workgraph.inspector.title": "Unidad de trabajo",
  "workgraph.inspector.close": "Cerrar",
  "workgraph.fact.sequence": "Secuencia congelada",
  "workgraph.fact.dependencies": "Dependencias",
  "workgraph.fact.baseCommit": "Commit base",
  "workgraph.fact.updated": "Actualizada",
  "workgraph.fact.run": "Ejecución",
  "workgraph.fact.attempt": "Intento",
  "workgraph.fact.candidate": "Candidato",
  "workgraph.fact.candidateCommit": "Commit del candidato",
  "workgraph.fact.candidateTree": "Árbol del candidato",
  "workgraph.fact.gate": "Puerta de calidad",
  "workgraph.fact.verifier": "Verificador",
  "workgraph.fact.reviewer": "Revisor",
  "workgraph.notRecorded": "NOT RECORDED",
  "workgraph.noGate": "NO GATE RECORDED",
  "workgraph.noReceipt": "NO RECEIPT",
  "workgraph.participant.title": "Participante y sesión",
  "workgraph.participant.open": "Abrir participante Implementador",
  "workgraph.participant.emptyTitle": "Sin sesión de proveedor",
  "workgraph.participant.emptyDescription":
    "No hay ninguna sesión de proveedor vinculada a este Intento.",
  "workgraph.participant.none":
    "No hay ninguna sesión de proveedor registrada para el Intento de esta unidad de trabajo.",
  "workgraph.inconsistency.title":
    "Inconsistencia registrada o evidencia faltante",
  "workgraph.inconsistency.hint":
    "Office muestra estas condiciones; no repara los datos del grafo ni de la evidencia.",
  "workgraph.selectionHint":
    "Seleccionar una unidad mantiene la Campaña, la pestaña y la unidad de trabajo exactas en la URL para que la recarga y el historial del navegador restauren el mismo contexto de inspección.",
  "workgraph.missing.candidateNotBound":
    "La unidad de trabajo está registrada SUCCEEDED pero no hay ningún Candidato vinculado.",
  "workgraph.missing.gateNotRecorded":
    "No hay ninguna decisión de Puerta de calidad registrada para el Candidato vinculado.",
  "workgraph.missing.verifierReceipt":
    "No hay ningún recibo del verificador registrado.",
  "workgraph.missing.reviewerReceipt":
    "No hay ningún recibo del revisor registrado.",
  "workgraph.missing.attemptNotBound":
    "La unidad de trabajo está registrada RUNNING pero no hay ningún Intento vinculado.",
  "workgraph.presentation.ready": "READY (derivado)",
  "workgraph.presentation.waiting": "WAITING (derivado)",
  "workgraph.presentation.blocked": "BLOCKED (derivado)",
  "workgraph.presentation.running": "RUNNING",
  "workgraph.presentation.succeeded": "SUCCEEDED",
  "workgraph.presentation.failed": "FAILED",
  "workgraph.presentation.cancelled": "CANCELLED",
  "workgraph.presentation.unknown": "UNKNOWN",
  "workgraph.presentation.inconsistent": "INCONSISTENT",
  "workgraph.explanation.ready":
    "Registrado PENDING con todas las dependencias registradas SUCCEEDED (o sin dependencias). Es un hecho de dependencia, no el progreso de planificación.",
  "workgraph.explanation.waiting":
    "Registrado PENDING mientras al menos una dependencia no está SUCCEEDED. Es un hecho de dependencia, no una previsión de ejecución.",
  "workgraph.explanation.blocked":
    "Registrado PENDING mientras una dependencia está FAILED o CANCELLED.",
  "workgraph.explanation.running":
    "Estado exacto registrado de la unidad de trabajo.",
  "workgraph.explanation.succeeded":
    "Estado exacto registrado de la unidad de trabajo.",
  "workgraph.explanation.failed":
    "Estado exacto registrado de la unidad de trabajo.",
  "workgraph.explanation.cancelled":
    "Estado exacto registrado de la unidad de trabajo.",
  "workgraph.explanation.unknown":
    "Estado exacto registrado de la unidad de trabajo.",
  "workgraph.explanation.inconsistent":
    "Registrado PENDING con una dependencia que no está presente en la proyección de esta Campaña. La interfaz no repara el grafo.",
  "workgraph.issue.missingDependency":
    "La unidad de trabajo {unit} depende de {dependency}, que no forma parte de la proyección de esta Campaña.",
  "workgraph.issue.selfDependency":
    "La unidad de trabajo {unit} depende de sí misma.",
  "workgraph.issue.cycle":
    "El grafo de dependencias registrado contiene un ciclo. La alternativa visual coloca las unidades por la secuencia congelada; no se repararon datos del grafo.",
  "workgraph.issue.duplicateUnit":
    "La unidad de trabajo {unit} está registrada más de una vez.",
  "workgraph.issue.duplicateTask":
    "La tarea {task} está registrada más de una vez.",
  "workgraph.issue.sequenceOrder":
    "La unidad de trabajo {unit} (secuencia {sequence}) depende de {dependency} (secuencia {dependencySequence}); la secuencia registrada no sigue la dependencia.",
  "workgraph.issue.unknownStatus":
    "La unidad de trabajo {unit} tiene un estado registrado no reconocido {status}.",

  "diff.loading": "Cargando el diff de archivos del candidato…",
  "diff.error.title": "Diff no disponible.",
  "diff.error.fallback": "No se pudo cargar el diff del candidato.",
  "diff.title": "Archivos modificados",
  "diff.description":
    "Base congelada exacta hasta el commit exacto del Candidato. Core lee objetos Git; no ejecuta el Candidato.",
  "diff.totals.aria": "Totales del diff",
  "diff.totals.shown": "mostrados",
  "diff.totals.file": "archivo",
  "diff.totals.files": "archivos",
  "diff.totals.patch": "{size} de parche",
  "diff.revision.base": "Commit base",
  "diff.revision.candidate": "Commit del candidato",
  "diff.revision.tree": "Árbol del candidato",
  "diff.revision.copyBase": "Copiar SHA del commit base",
  "diff.revision.copyCandidate": "Copiar SHA del commit del candidato",
  "diff.revision.copyTree": "Copiar SHA del árbol del candidato",
  "diff.revision.candidateLabel": "Candidato",
  "diff.revision.implementer": "implementador {id}",
  "diff.revision.gateIdentity": "Identidad de la Puerta",
  "diff.gate.noneRecorded": "Sin decisión de Puerta registrada",
  "diff.truncated.files":
    "Core devolvió solo los primeros {count} archivos modificados. La lista de rutas está truncada en el límite de Core; no se infiere ningún archivo faltante.",
  "diff.truncated.patch":
    "Al menos un parche se truncó en el límite de bytes de Core. El texto truncado se etiqueta por archivo.",
  "diff.gitStat": "Estadística de git diff:",
  "diff.noDiffStat": "sin estadística de diff registrada",
  "diff.empty.title": "Sin archivos modificados",
  "diff.empty.description":
    "Core resolvió ambas revisiones, pero el árbol del candidato no tiene diferencias de archivos respecto a la base registrada.",
  "diff.fileList.aria": "Archivos modificados",
  "diff.status.added": "añadido",
  "diff.status.deleted": "eliminado",
  "diff.status.modified": "modificado",
  "diff.omitted.binary": "binario",
  "diff.omitted.large": "grande",
  "diff.omitted.notAFile": "no es un archivo",
  "diff.omitted.nonUtf8": "no UTF-8",
  "diff.omitted.budget": "presupuesto",
  "diff.omitted.binaryDescription":
    "Archivo binario; Core no genera un parche de texto.",
  "diff.omitted.tooLargeDescription":
    "El archivo supera el límite de texto de 512 KiB de Core; no se genera ningún parche.",
  "diff.omitted.notAFileDescription":
    "Enlace simbólico o gitlink; Core no lo sigue.",
  "diff.omitted.nonUtf8Description":
    "El parche no es UTF-8 válido; Core no adivina una codificación.",
  "diff.omitted.budgetDescription":
    "Parche omitido porque se alcanzó el presupuesto total de bytes del diff.",
  "diff.viewer.mode": "modo {oldMode} → {newMode}",
  "diff.viewer.wrap": "Ajustar líneas",
  "diff.viewer.copyPatch": "Copiar parche de {path}",
  "diff.viewer.patchTruncated":
    "Parche truncado en el límite de bytes de Core. Solo se muestran las líneas visibles.",
  "diff.viewer.noPatchTitle": "Sin parche de texto.",
  "diff.viewer.noPatchDescription":
    "Core no devolvió ningún parche para este archivo.",
  "diff.select.title": "Selecciona un archivo modificado",
  "diff.select.description":
    "Elige un archivo de la lista de archivos modificados para leer su parche unificado acotado.",
  "diff.copy.copy": "Copiar",
  "diff.copy.copied": "Copiado",
  "diff.copy.unavailable":
    "Portapapeles no disponible en este contexto del navegador.",
  "diff.unifiedAria": "Diff unificado de {path}",
  "diff.provenance.omitted":
    "Archivos que omitieron el cuerpo del parche: {count}",

  "pr.title": "Pull request de GitHub",
  "pr.description":
    "Core usa la conexión cifrada de GitHub. Los tokens nunca llegan a esta página; la protección de ramas y las comprobaciones requeridas siguen siendo autoritativas en GitHub.",
  "pr.binding.base": "base {branch}",
  "pr.binding.refresh": "Actualizar",
  "pr.binding.refreshAria": "Actualizar el vínculo de GitHub del Proyecto",
  "pr.binding.loading": "Leyendo el vínculo de GitHub del Proyecto…",
  "pr.binding.unbound":
    "Este Proyecto no está vinculado a un repositorio de GitHub. Las lecturas y acciones de pull request no están disponibles hasta vincular el Proyecto en Proyectos. Core no infiere un repositorio ni un PR.",
  "pr.error.title": "La operación de pull request falló",
  "pr.error.binding": "No se pudo leer el vínculo de GitHub del Proyecto.",
  "pr.error.read": "No se pudo leer el pull request.",
  "pr.error.comments": "No se pudieron leer los comentarios del pull request.",
  "pr.error.comment": "No se pudo publicar el comentario.",
  "pr.error.diff": "No se pudo leer el diff del pull request.",
  "pr.error.review": "No se pudo solicitar la revisión.",
  "pr.error.merge": "No se aceptó la fusión.",
  "pr.error.open": "No se abrió el pull request.",
  "pr.merge.blockedTitle": "Fusión bloqueada por la lectura reciente de Core.",
  "pr.lookup.label": "Número de pull request",
  "pr.lookup.help":
    "Lee un PR existente de GitHub. No se inventa ningún PR a partir de un candidato.",
  "pr.lookup.reading": "Leyendo…",
  "pr.lookup.read": "Leer PR y comprobaciones",
  "pr.checks.title": "Comprobaciones",
  "pr.checks.fetched": "obtenidas {date}",
  "pr.checks.empty":
    "GitHub no informó de ninguna ejecución de comprobación ni estado de commit para este head. No se infiere ningún éxito.",
  "pr.checks.table.check": "Comprobación",
  "pr.checks.table.status": "Estado",
  "pr.checks.table.conclusion": "Conclusión",
  "pr.checks.table.source": "Origen",
  "pr.checks.checkRun": "ejecución de comprobación",
  "pr.checks.commitStatus": "estado de commit",
  "pr.checks.status": "estado",
  "pr.checks.truncated":
    "Los resultados de las comprobaciones se truncaron en el límite de Core. La preparación para fusión sigue bloqueada hasta que haya una lectura reciente completa.",
  "pr.diff.title": "Diff del pull request",
  "pr.diff.meta": "{bytes} bytes · obtenido {date}",
  "pr.diff.headMismatch":
    "El head de este pull request no coincide con el commit registrado del Candidato. El diff se muestra para el pull request, no como evidencia del Candidato.",
  "pr.diff.truncated":
    "Diff del pull request truncado en el límite de bytes de Core.",
  "pr.diff.aria": "Diff unificado del pull request {number}",
  "pr.diff.read": "Leer diff del PR",
  "pr.diff.reading": "Leyendo diff…",
  "pr.facts.head": "Head",
  "pr.facts.base": "Base",
  "pr.facts.mergeable": "Fusionable en GitHub",
  "pr.facts.changes": "Cambios",
  "pr.facts.gate": "Puerta",
  "pr.facts.checked": "Comprobado",
  "pr.facts.headMatches": "coincide con el Candidato",
  "pr.facts.headMismatch": "no coincide con el Candidato",
  "pr.facts.mergeableUnknown": "desconocido (GitHub no lo ha calculado)",
  "pr.facts.mergeableYes": "sí",
  "pr.facts.mergeableNo": "no",
  "pr.facts.mergeableState": "estado {state}",
  "pr.facts.changesValue": "Archivos: {files} · +{additions} / −{deletions}",
  "pr.facts.gateNone": "sin decisión de Puerta registrada",
  "pr.actions.freshRead": "Lectura reciente",
  "pr.comments.title": "Comentarios",
  "pr.comments.shown": "{count} mostrados",
  "pr.comments.loading": "Leyendo comentarios…",
  "pr.comments.emptyTitle": "Sin comentarios",
  "pr.comments.emptyDescription":
    "GitHub no devolvió ningún comentario de incidencia o revisión para este pull request.",
  "pr.comments.unknownAuthor": "autor desconocido",
  "pr.comments.truncatedBody":
    "Cuerpo del comentario truncado por el límite de Core.",
  "pr.comments.listTruncated":
    "Lista de comentarios truncada en el límite de Core.",
  "pr.comments.addLabel": "Añadir un comentario",
  "pr.comments.placeholder": "Registra un hallazgo o una solicitud concreta.",
  "pr.comments.post": "Publicar comentario",
  "pr.comments.posting": "Publicando…",
  "pr.notice.comment": "GitHub aceptó el comentario a través de Core.",
  "pr.review.title": "Solicitar revisión",
  "pr.review.logins": "Usuarios de revisores",
  "pr.review.help":
    "Usuarios de GitHub separados por comas. Una solicitud no es una aprobación.",
  "pr.review.empty": "Introduce al menos un usuario de GitHub para revisar.",
  "pr.review.request": "Solicitar revisión",
  "pr.review.requesting": "Solicitando…",
  "pr.notice.review":
    "Revisión solicitada a {reviewers}. No se infiere ninguna aprobación.",
  "pr.merge.title": "Fusión autorizada",
  "pr.merge.hint":
    "sin fusión automática · Core relee el PR y las comprobaciones justo antes de fusionar",
  "pr.merge.expectedHead": "Head esperado",
  "pr.merge.expectedHeadDetail":
    "queda fijado en la solicitud de fusión. GitHub sigue aplicando la protección de ramas y las comprobaciones requeridas. Una respuesta bloqueada se muestra como bloqueada, nunca como éxito.",
  "pr.merge.method": "Método de fusión",
  "pr.merge.squash": "Squash",
  "pr.merge.mergeCommit": "Commit de fusión",
  "pr.merge.rebase": "Rebase",
  "pr.merge.confirm":
    "Confirmo explícitamente esta fusión del head esperado exacto.",
  "pr.merge.submit": "Fusionar pull request",
  "pr.merge.merging": "Fusionando…",
  "pr.merge.disabled":
    "La fusión está deshabilitada hasta que la lectura reciente de Core informe un head limpio y coincidente con comprobaciones exitosas completas.",
  "pr.merge.noSha": "un commit de fusión registrado por GitHub",
  "pr.notice.merge": "Fusionado como {sha}. {message}",
  "pr.notice.open":
    "Pull request #{number} abierto. Core verificó que la rama head resolvía al commit exacto del Candidato.",
  "pr.open.summary": "Abrir un pull request desde una rama exacta",
  "pr.open.hint": "Core verifica que la rama de GitHub resuelve a",
  "pr.open.hintSuffix":
    "Una rama faltante o no coincidente es un resultado bloqueado tipado.",
  "pr.open.head": "Rama head",
  "pr.open.title": "Título",
  "pr.open.body": "Cuerpo",
  "pr.open.draft": "Abrir como borrador",
  "pr.open.opening": "Abriendo…",
  "pr.open.submit": "Abrir pull request",

  "evidence.receipts.role": "Rol",
  "evidence.receipts.result": "Resultado",
  "evidence.receipts.evidence": "Evidencia",
  "evidence.receipts.principal": "Principal",
  "evidence.receipts.received": "Recibido",
  "evidence.receipts.noReceipt": "sin recibo registrado",
  "evidence.receipts.receipt": "recibo {id}",
  "evidence.provenance":
    "modelo {role}: {provider}/{model} · reserva {reservation} · solicitud {request} · {usage}",
  "evidence.providerNotRecorded": "proveedor no registrado",
  "evidence.modelNotRecorded": "modelo no registrado",
  "evidence.usage":
    "{input} entrada / {output} salida / {total} total / {cost}",
  "evidence.usageUnmeasured": "uso UNMEASURED",
  "evidence.noFindings": "No hay hallazgos registrados.",
  "evidence.gate.pending":
    "no hay ninguna decisión de Puerta de Core registrada para el candidato {id}. Los recibos faltantes o la evidencia no superada no son aprobación.",
  "evidence.gate.decided": "decidida {date}",
  "evidence.gate.noReasons": "No hay motivos registrados.",
  "evidence.finding.points": "{points} puntos",
  "evidence.repair.title": "Autorización de reparación",
  "evidence.repair.detail": "{points} puntos · ciclo {cycle} · {reason}",
  "evidence.identity.commit": "Commit",
  "evidence.identity.tree": "Árbol",
  "evidence.identity.attempt": "Intento",
  "evidence.identity.implementer": "Implementador",
  "evidence.identity.finalSource": "Origen final",
  "evidence.identity.recorded": "Registrado",
  "evidence.finalSource.model": "Final del modelo",
  "evidence.finalSource.modelDetail":
    "El proveedor devolvió una respuesta final normal.",
  "evidence.finalSource.salvage": "Rescate por estancamiento",
  "evidence.finalSource.salvageDetail":
    "Finalización determinista tras el diagnóstico de estancamiento del Core; el bucle del modelo ya se había detenido.",
  "evidence.gate.finalSource": "Origen final del candidato:",

  "projectFiles.title": "Archivos del Proyecto",
  "projectFiles.description":
    "Proyección de solo lectura del repositorio registrado del Proyecto. Office lee objetos Git exactos; nunca escribe archivos, sigue enlaces simbólicos ni guarda una segunda copia de la documentación.",
  "projectFiles.loading": "Cargando el repositorio del Proyecto…",
  "projectFiles.back": "Volver a Proyectos",
  "projectFiles.notFoundTitle": "Proyecto no encontrado",
  "projectFiles.notFoundDescription":
    "No hay ningún Proyecto {id} registrado en Core.",
  "projectFiles.identifierFallback": "identificador",
  "projectFiles.staleTitle": "El vínculo del repositorio está desactualizado",
  "projectFiles.staleDescription":
    "Core revalidó el repositorio registrado y ya no coincide con la identidad congelada del Proyecto ni con el commit esperado. Office no leerá archivos de un repositorio no verificado.",
  "projectFiles.unavailableTitle": "Repositorio del Proyecto no disponible",
  "projectFiles.error.project": "No se pudo cargar el Proyecto registrado.",
  "projectFiles.error.root": "No se pudo leer la raíz del repositorio.",
  "projectFiles.error.directory": "No se pudo leer este directorio.",
  "projectFiles.error.file": "No se pudo leer este archivo en esta revisión.",
  "projectFiles.meta.revision": "Revisión {id}",
  "projectFiles.meta.frozenBase": "Base congelada",
  "projectFiles.meta.commit": "Commit",
  "projectFiles.meta.identity": "Identidad del repositorio",
  "projectFiles.invalidRevision":
    "El parámetro ref no es un ID de commit Git completo de 40 o 64 caracteres, por lo que Office muestra la revisión base congelada.",
  "projectFiles.breadcrumb": "Ruta de navegación del repositorio",
  "projectFiles.repository": "Repositorio",
  "projectFiles.revision": "Revisión",
  "projectFiles.filter.label": "Filtrar este directorio",
  "projectFiles.filter.placeholder": "Filtrar por nombre o ruta",
  "projectFiles.ref.frozenBase": "Base congelada · {id}",
  "projectFiles.ref.commit": "Commit · {id}",
  "projectFiles.tree.title": "Árbol del repositorio",
  "projectFiles.tree.entries": "Entradas: {count}",
  "projectFiles.tree.parent": "Directorio superior",
  "projectFiles.tree.loading": "Leyendo directorio…",
  "projectFiles.tree.errorTitle": "Directorio no disponible",
  "projectFiles.tree.count": "Mostrando {shown} de {total} entradas{filter}.",
  "projectFiles.tree.truncated":
    "Este directorio tiene más entradas de las que Core devuelve en una página acotada. Abre un directorio más específico.",
  "projectFiles.tree.skipped":
    "Entradas ocultas con nombres no admitidos: {count}.",
  "projectFiles.tree.emptyTitle": "Directorio vacío",
  "projectFiles.tree.emptyDescription":
    "Este directorio está rastreado pero no contiene entradas en la revisión seleccionada.",
  "projectFiles.tree.noMatchTitle": "Sin entradas coincidentes",
  "projectFiles.tree.noMatchDescription":
    "Cambia el filtro o bórralo para volver a ver este directorio.",
  "projectFiles.tree.clearFilter": "Borrar filtro",
  "projectFiles.entry.openDirectory": "Abrir directorio {path}",
  "projectFiles.entry.openFile": "Abrir archivo {path}",
  "projectFiles.kind.directory": "directorio",
  "projectFiles.kind.symlink": "enlace simbólico",
  "projectFiles.kind.submodule": "submódulo",
  "projectFiles.kind.file": "archivo",
  "projectFiles.file.loading": "Leyendo archivo…",
  "projectFiles.file.errorTitle": "Archivo no disponible",
  "projectFiles.file.backToDirectory": "Volver al directorio",
  "projectFiles.file.selectTitle": "Selecciona un archivo",
  "projectFiles.file.selectDescription":
    "Elige un archivo del árbol del repositorio para leer su proyección acotada de solo lectura. Los directorios se abren en el lugar y admiten navegación por teclado.",
  "projectFiles.file.notSelectedTitle": "Archivo no seleccionado",
  "projectFiles.file.notSelectedDescription":
    "La ruta seleccionada no está disponible en la proyección actual del directorio.",
  "projectFiles.file.binary": "Binario",
  "projectFiles.file.large": "Archivo grande",
  "projectFiles.file.notFollowed": "No seguido",
  "projectFiles.file.markdown": "Markdown",
  "projectFiles.file.path": "Ruta",
  "projectFiles.file.revision": "Revisión",
  "projectFiles.file.blob": "Blob",
  "projectFiles.file.mode": "Modo",
  "projectFiles.file.size": "Tamaño",
  "projectFiles.file.lines": "Líneas",
  "projectFiles.file.provenance": "Procedencia",
  "projectFiles.file.tooLarge":
    "Este archivo pesa {size} y supera el límite de proyección de 512 KiB de Office. Se muestran sus metadatos; el contenido no está disponible en el navegador.",
  "projectFiles.file.binaryDescription":
    "El contenido binario o no UTF-8 no se representa. Office solo muestra los metadatos Git exactos de este blob.",
  "projectFiles.file.symlinkDescription":
    "Esta entrada es un enlace simbólico. Office no sigue enlaces simbólicos del repositorio.",
  "projectFiles.file.submoduleDescription":
    "Esta entrada es un submódulo o gitlink. Office no inspecciona el contenido de los submódulos.",
  "projectFiles.file.emptyTitle": "Archivo vacío",
  "projectFiles.file.emptyDescription":
    "Este archivo está rastreado pero no tiene contenido en la revisión seleccionada.",
  "projectFiles.file.rendering": "Representación de la documentación",
  "projectFiles.file.preview": "Vista previa",
  "projectFiles.file.source": "Código",
  "projectFiles.file.markdownNote":
    "Subconjunto seguro de Markdown. El HTML sin procesar se muestra como texto y nunca se ejecuta; los enlaces relativos y de script no se siguen.",
  "projectFiles.codeAria": "Contenido de {path}",
  "projectFiles.codeTruncated":
    "Mostrando las primeras {shown} de {total} líneas. El archivo completo no se representa en Office.",
  "projectFiles.selectedNote": "{path} seleccionado de la revisión {revision}.",

  "settings.title": "Configuración",
  "settings.description.access":
    "Revisa el acceso local y remoto privado, empareja dispositivos de confianza y revoca sesiones.",
  "settings.description.profiles":
    "Crea perfiles de ejecución versionados y propiedad de Core, solo-política, para operaciones, progreso, autoStart y política de revisión. Un perfil es configuración, no autorización; las rutas de modelo viven en Agentes.",
  "settings.description.providers":
    "Configura rutas de proveedor propiedad de Core y la política de revisión. Las credenciales se cifran en reposo y nunca se devuelven tras el envío. Una ruta configurada no es prueba de inferencia de código en vivo.",
  "settings.loading": "Cargando configuración…",
  "settings.error.load": "No se pudo cargar la configuración de proveedores.",
  "settings.error.stale":
    "La configuración mostrada puede estar desactualizada.",
  "settings.refresh": "Actualizar",
  "settings.meta.providers": "Proveedores: {count}",
  "settings.meta.fetched": "Obtenido {date}",
  "settings.tabs.label": "Secciones de configuración",
  "settings.tabs.profiles": "Perfiles de ejecución",
  "settings.tabs.providers": "Proveedores y modelos",
  "settings.tabs.runtime": "Política del entorno",
  "settings.tabs.access": "Acceso y dispositivos",
  "settings.providers.emptyTitle": "Sin rutas de proveedor",
  "settings.providers.emptyDescription":
    "Core no devolvió ninguna entrada del catálogo de proveedores.",
  "settings.provider.credentialConfigured": "credencial configurada",
  "settings.provider.notConfigured": "no configurado",
  "settings.provider.enabled": "habilitado",
  "settings.provider.disabled": "deshabilitado",
  "settings.provider.defaultRoute": "ruta predeterminada",
  "settings.provider.model": "Modelo",
  "settings.provider.currentModel": "Modelo actual",
  "settings.provider.modelSelector": "Modelo",
  "settings.provider.modelSelectorHelp":
    "El selector muestra el modelo actual, el predeterminado del proveedor y los modelos descubiertos. Busca para acotar la lista.",
  "settings.provider.modelCurrentSuffix": " (actual)",
  "settings.provider.endpoint": "Endpoint",
  "settings.provider.authModes": "Modos de autenticación",
  "settings.provider.chatgptOauth": "ChatGPT OAuth",
  "settings.provider.revision": "Revisión",
  "settings.provider.updated": "Actualizado",
  "settings.provider.verification.aria": "Ruta de verificación",
  "settings.provider.verification.route": "Ruta configurada",
  "settings.provider.verification.routeDetail":
    "Una ruta y una credencial guardadas son configuración, no prueba de acceso.",
  "settings.provider.verification.catalog": "Catálogo de modelos",
  "settings.provider.verification.catalogNotRun":
    "No descubierto en este proceso de Core. No se ha evaluado ningún endpoint de catálogo.",
  "settings.provider.verification.credential": "Credencial",
  "settings.provider.verification.credentialMissing":
    "No hay ninguna credencial guardada para esta ruta de proveedor.",
  "settings.provider.verification.credentialRejected":
    "El endpoint del catálogo rechazó la credencial guardada. Es una señal de permiso para ese endpoint, no prueba sobre la inferencia.",
  "settings.provider.verification.credentialPresent":
    "Hay una credencial guardada. La presencia es configuración; una respuesta del catálogo no valida el acceso de inferencia.",
  "settings.provider.verification.test": "Prueba de conexión",
  "settings.provider.verification.testDetail": "{detail}; modelo {model}",
  "settings.provider.verification.testNotRun":
    "No se ejecutó en esta carga de página. Una lista de modelos no es inferencia de código.",
  "settings.provider.verification.inference": "Inferencia de código",
  "settings.provider.verification.inferenceDetail":
    "Ninguna inferencia de pago está autorizada ni demostrada por una respuesta de /models.",
  "settings.provider.listed": "en la lista",
  "settings.provider.notListed": "no está en la lista",
  "settings.provider.catalog.aria": "Catálogo de modelos",
  "settings.provider.catalog.title": "Catálogo de modelos",
  "settings.provider.catalog.description":
    "Un catálogo real del proveedor sustenta los ID de modelo. Es descubrimiento, no prueba de inferencia de código.",
  "settings.provider.catalog.discovering": "Descubriendo…",
  "settings.provider.catalog.discover": "Descubrir modelos",
  "settings.provider.catalog.emptyConfigured":
    "No hay ningún descubrimiento de modelos registrado en este proceso de Core. Ejecuta el descubrimiento para leer el catálogo del proveedor.",
  "settings.provider.catalog.emptyUnconfigured":
    "No hay ningún descubrimiento de modelos registrado en este proceso de Core. Configura primero la conexión.",
  "settings.provider.catalog.search": "Buscar modelos catalogados",
  "settings.provider.catalog.searchPlaceholder": "Filtrar por ID de modelo",
  "settings.provider.catalog.filtered":
    "{shown} de {total} modelos catalogados",
  "settings.provider.catalog.noMatches":
    "Ningún modelo catalogado coincide con esta búsqueda.",
  "settings.provider.catalog.source": "Origen: {source}",
  "settings.provider.catalog.endpointUnsupported":
    "Este proveedor no publica un catálogo de modelos en la URL de catálogo configurada. Es un hecho del endpoint de catálogo, no una conclusión sobre la credencial. Usa la configuración avanzada solo si el proveedor documenta un ID de modelo.",
  "settings.provider.catalog.lastKnown":
    "Último catálogo correcto en este proceso de Core: {count} modelos, observado {date}.",
  "settings.provider.catalog.noModels":
    "No se devolvieron ID de modelo. Core no los inventa.",
  "settings.provider.baseUrl": "URL base",
  "settings.provider.replaceCredential":
    "Reemplazar credencial (deja vacío para conservar la actual)",
  "settings.provider.credential": "Credencial del proveedor",
  "settings.provider.credentialUnchanged": "sin cambios",
  "settings.provider.credentialPlaceholder": "clave API del proveedor",
  "settings.provider.credentialHelp":
    "Core cifra las credenciales, nunca las devuelve al navegador ni las muestra en las filas de auditoría.",
  "settings.provider.advancedRoute": "Ruta manual avanzada",
  "settings.provider.advancedRouteHint":
    "Usa estos controles solo cuando el proveedor no publique catálogo o documente un endpoint obligatorio. Un modelo manual permanece sin verificar hasta que un catálogo del proveedor lo respalde.",
  "settings.provider.manualModel":
    "Avanzado: ID de modelo manual (sin verificar)",
  "settings.provider.manualModelHelp":
    "Core mantiene esta ruta sin verificar hasta que el proveedor anuncie el modelo exacto. Los usuarios normales pueden seleccionar arriba un modelo descubierto.",
  "settings.provider.maxInputTokens": "Máximo de tokens de entrada",
  "settings.provider.maxOutputTokens": "Máximo de tokens de salida",
  "settings.provider.boundsNotReported": "Core no lo informa",
  "settings.provider.boundsHelp":
    "Deja un campo vacío para conservar el valor actual. Core guarda estos límites para las nuevas llamadas al proveedor y acepta un valor positivo incluso por debajo del requisito estructurado del Lead; el preflight posterior del modelo bloquea la llamada e informa el valor requerido. Las cotizaciones de precio congeladas y las autorizaciones no cambian.",
  "settings.provider.leadRequirement":
    "Requisito estructurado del Lead: {base} tokens de salida por llamada, con un techo de {retry} tokens en el reintento de truncamiento permitido. Core bloquea una llamada por debajo del requisito.",
  "settings.provider.boundsInvalid":
    "{field} debe ser un número entero de tokens mayor que cero.",
  "settings.provider.connectionDetails": "Detalles de conexión",
  "settings.provider.enabledLabel": "Habilitado",
  "settings.provider.defaultLabel":
    "Ruta predeterminada para las llamadas a modelo de Core",
  "settings.provider.saving": "Guardando…",
  "settings.provider.save": "Guardar configuración",
  "settings.provider.working": "Procesando…",
  "settings.provider.test": "Probar conexión",
  "settings.provider.revoke": "Revocar credencial",
  "settings.provider.revokeConfirm":
    "¿Revocar la credencial guardada de {provider}? Core deshabilitará esta ruta de proveedor. Los vínculos de Campaña ya congelados conservan su ruta registrada; ninguna nueva llamada a modelo de Core podrá usar la credencial.",
  "settings.provider.revoking": "Revocando…",
  "settings.provider.confirmRevoke": "Confirmar revocación",
  "settings.provider.keepCredential": "Conservar credencial",
  "settings.provider.saved":
    "Configuración guardada. La credencial no se devolvió a esta página.",
  "settings.provider.saveFailed": "No se pudo guardar el proveedor.",
  "settings.provider.discoveryFailed": "No se pudo descubrir los modelos.",
  "settings.provider.testFailed": "La prueba de conexión falló.",
  "settings.provider.revoked": "Credencial revocada y proveedor deshabilitado.",
  "settings.provider.revokeFailed": "No se pudo revocar la credencial.",
  "settings.provider.auditError":
    "No se pudo cargar la auditoría de configuración.",
  "settings.provider.testTitle": "Prueba de conexión:",
  "settings.provider.testModel": "modelo",
  "settings.provider.models": "Modelos: {models}",
  "settings.provider.testNote":
    "Una lista de modelos no certifica acceso, precios ni inferencia de código.",
  "settings.provider.audit.title": "Auditoría de configuración ({count})",
  "settings.provider.audit.error":
    "{error} El historial de auditoría es desconocido, no vacío.",
  "settings.provider.audit.retry": "Reintentar auditoría",
  "settings.provider.audit.emptyTitle": "Sin entradas de auditoría",
  "settings.provider.audit.emptyDescription":
    "Core devolvió un historial de auditoría vacío para este proveedor.",
  "settings.provider.audit.revision": "Revisión",
  "settings.provider.audit.action": "Acción",
  "settings.provider.audit.actor": "Actor",
  "settings.provider.audit.detail": "Detalle",
  "settings.provider.audit.time": "Hora",
  "settings.runtime.title": "Política de revisión y entorno",
  "settings.runtime.hint":
    "Esta política es independiente de una ruta de proveedor o de la autorización de una Campaña",
  "settings.runtime.description":
    "Esta política describe el comportamiento de las llamadas al modelo revisor. Las llamadas al revisor pueden incurrir en cargos del proveedor; el verificador siempre ejecuta los checks congelados de forma independiente.",
  "settings.runtime.enable":
    "Habilitar llamadas al modelo revisor (ruta de proveedor de pago)",
  "settings.runtime.alwaysOn":
    "Las llamadas al modelo revisor están siempre habilitadas para cada candidato; no hay interruptor de apagado. Si la ruta del revisor no está disponible, los candidatos fallan cerrado y nunca se aceptan sin evidencia de revisión.",
  "settings.runtime.current": "Actual: {mechanism} · actualizado {date}",
  "settings.runtime.notLoaded": "Política del entorno no cargada.",
  "settings.runtime.save": "Guardar política del entorno",
  "settings.runtime.saved": "Política de revisión del entorno guardada.",
  "settings.runtime.saveFailed":
    "No se pudo actualizar la política del entorno.",
  "settings.boundaries.title": "Límites de configuración",
  "settings.boundaries.openRuntime": "Abrir diagnóstico del entorno",
  "settings.boundaries.credentials": "Credenciales del proveedor",
  "settings.boundaries.credentialsDetail":
    "Cifradas por Core; nunca se devuelven a este navegador.",
  "settings.boundaries.frozen": "Campañas congeladas",
  "settings.boundaries.frozenDetail":
    "Las revisiones del proveedor no reescriben un vínculo ya congelado de Campaña o Delegación.",
  "settings.boundaries.test": "Prueba de conexión",
  "settings.boundaries.testDetail":
    "Solo lee la lista de modelos del proveedor. No es inferencia de código.",
  "settings.boundaries.oauth": "ChatGPT OAuth",
  "settings.boundaries.oauthDetail":
    "Los estados OAuth de proveedor no admitidos siguen visibles como bloqueados o no aplicables; Office no afirma autenticación de Codex en vivo.",
  "settings.boundaries.fingerprint": "Huella de la credencial",
  "settings.boundaries.fingerprintDetail":
    "Las filas de configuración incluyen una huella no secreta; el valor de la credencial nunca se muestra.",

  "execProfiles.title": "Perfiles de ejecución ({count})",
  "execProfiles.description":
    "Configuración de operador versionada solo-política. Las rutas de modelo viven en Agentes → agents.routes; un perfil solo define operations, progress, autoStart y reviewPolicy.",
  "execProfiles.newProfile": "Nuevo perfil",
  "execProfiles.refresh": "Actualizar",
  "execProfiles.meta":
    "Obtenido {date} · {providers} contexto(s) de proyecto con política",
  "execProfiles.loading": "Cargando perfiles de ejecución…",
  "execProfiles.unavailableTitle": "Perfiles de ejecución no disponibles",
  "execProfiles.error.load": "No se pudieron cargar los perfiles de ejecución.",
  "execProfiles.error.resolution":
    "La resolución del perfil del Proyecto no está disponible.",
  "execProfiles.error.reload": "No se pudo recargar la revisión actual.",
  "execProfiles.error.save": "No se pudo guardar el perfil de ejecución.",
  "execProfiles.error.defaultSet":
    "No se pudo establecer el perfil predeterminado.",
  "execProfiles.error.defaultCleared":
    "No se pudo borrar el perfil predeterminado.",
  "execProfiles.error.stale":
    "{error} Los perfiles mostrados pueden estar desactualizados.",
  "execProfiles.emptyTitle": "Sin perfiles de ejecución",
  "execProfiles.emptyDescription":
    "Crea un perfil solo-política con límites técnicos, supervisión de progreso, autoStart y reviewPolicy. Las rutas de modelo se configuran en Agentes.",
  "execProfiles.emptyAction": "Crear perfil de ejecución",
  "execProfiles.table.profile": "Perfil",
  "execProfiles.table.category": "Categoría",
  "execProfiles.table.revision": "Revisión",
  "execProfiles.table.hash": "Hash de contenido",
  "execProfiles.table.executable": "Ejecutable",
  "execProfiles.table.defaults": "Predeterminados",
  "execProfiles.table.action": "Acción",
  "execProfiles.table.warnings": "Advertencias: {count}",
  "execProfiles.table.globalDefault": "GLOBAL DEFAULT",
  "execProfiles.table.projectDefault": "PROJECT {id}",
  "execProfiles.table.none": "ninguno",
  "execProfiles.table.edit": "Editar",
  "execProfiles.state.executable": "ejecutable",
  "execProfiles.state.draftNotExecutable": "borrador, no ejecutable",
  "execProfiles.notice.reloaded": "Revisión {revision} recargada.",
  "execProfiles.notice.saved":
    "Guardado {name}, revisión {revision} ({state}).",
  "execProfiles.notice.globalDefaultSet":
    "Predeterminado global establecido en {name}.",
  "execProfiles.notice.projectDefaultSet":
    "Predeterminado del Proyecto establecido en {name}.",
  "execProfiles.notice.globalDefaultCleared": "Predeterminado global borrado.",
  "execProfiles.notice.projectDefaultCleared":
    "Predeterminado del Proyecto borrado.",
  "execProfiles.category.BUDGET": "Económico",
  "execProfiles.category.BALANCED": "Equilibrado",
  "execProfiles.category.QUALITY": "Máxima calidad",
  "execProfiles.category.CUSTOM": "Personalizado",
  "execProfiles.validation.nameRequired": "El nombre es obligatorio.",
  "execProfiles.validation.nameTooLong":
    "El nombre debe tener como máximo 80 caracteres.",
  "execProfiles.validation.descriptionTooLong":
    "La descripción debe tener como máximo 500 caracteres.",
  "execProfiles.validation.riskRequired":
    "Selecciona al menos una clase de riesgo cuando el inicio autónomo está habilitado.",
  "execProfiles.validation.operationRange":
    "{field} debe estar entre {min} y {max}.",
  "execProfiles.validation.progressRange":
    "{field} debe estar entre {min} y {max}.",
  "execProfiles.progress.autonomyEnabled":
    "Activar diagnóstico autónomo y reparación acotada",
  "execProfiles.progress.autonomyHint":
    "Core valida de forma determinista los puntos del revisor, el cero crítico y los presupuestos de riesgo. R2/R3 siempre requieren una persona.",
  "execProfiles.progress.r0Points": "Presupuesto de puntos R0",
  "execProfiles.progress.r0Cycles": "Ciclos de reparación R0",
  "execProfiles.progress.r1Points": "Presupuesto de puntos R1 (máx. 5)",
  "execProfiles.progress.r1Cycles": "Ciclos de reparación R1 (máx. 1)",
  "execProfiles.validation.autonomyBudget":
    "La reparación autónoma requiere un presupuesto R0 positivo, como máximo 5 puntos/1 ciclo para R1 y presupuestos R2/R3 en cero.",
  "execProfiles.defaults.aria": "Predeterminados del perfil de ejecución",
  "execProfiles.defaults.title": "Predeterminados y perfil efectivo",
  "execProfiles.defaults.revision": "Revisión",
  "execProfiles.defaults.revisionId": "ID de revisión",
  "execProfiles.defaults.contentHash": "Hash de contenido",
  "execProfiles.defaults.warning":
    "Core informa advertencias para este perfil. Core lo rechazará como default o ruta de ejecución hasta resolver todas las advertencias.",
  "execProfiles.defaults.clearGlobal": "Borrar predeterminado global",
  "execProfiles.defaults.setGlobal": "Establecer predeterminado global",
  "execProfiles.defaults.project": "Proyecto predeterminado",
  "execProfiles.defaults.projectHelp":
    "Un predeterminado de Proyecto anula el predeterminado global solo para ese Proyecto.",
  "execProfiles.defaults.noProjects": "Sin Proyectos registrados",
  "execProfiles.defaults.clearProject": "Borrar predeterminado del Proyecto",
  "execProfiles.defaults.setProject": "Establecer predeterminado del Proyecto",
  "execProfiles.defaults.registerProject":
    "Registra un Proyecto para inspeccionar la resolución del predeterminado del Proyecto.",
  "execProfiles.defaults.resolutionError":
    "La resolución del Proyecto falló: {error}",
  "execProfiles.defaults.effective": "Efectivo para {project}: perfil",
  "execProfiles.defaults.effectiveRevision": "revisión {revision}, origen",
  "execProfiles.defaults.noDefault":
    "No existe ningún perfil de ejecución predeterminado para este Proyecto.",
  "execProfiles.editor.editTitle": "Editar {name}",
  "execProfiles.editor.newTitle": "Nuevo perfil de ejecución",
  "execProfiles.editor.description":
    "Cada guardado crea una revisión inmutable de política. La revisión esperada evita sobreescribir una edición más nueva del operador.",
  "execProfiles.editor.editingRevision": "Editando la revisión {revision}",
  "execProfiles.editor.stale":
    "Core rechazó este guardado porque el perfil cambió desde que se cargó. No se escribió ninguna revisión.",
  "execProfiles.editor.reload": "Recargar revisión actual",
  "execProfiles.editor.name": "Nombre",
  "execProfiles.editor.category": "Categoría",
  "execProfiles.editor.profileDescription": "Descripción",
  "execProfiles.advanced.title": "Progreso y autonomía",
  "execProfiles.advanced.hint":
    "Los umbrales de progreso activan el diagnóstico autónomo; el cortacircuitos por falta de progreso es la única parada automática. Tokens, tiempo, reintentos y coste son telemetría.",
  "execProfiles.operations.modelRequestTimeout":
    "Tiempo máximo de solicitud de modelo (s)",
  "execProfiles.operations.modelRequestTimeoutHelp":
    "Duración máxima de una solicitud de modelo, no una fecha límite de Campaña.",
  "execProfiles.operations.toolCallTimeout":
    "Tiempo máximo de llamada a herramienta (s)",
  "execProfiles.operations.maxRequestBytes": "Bytes máximos de solicitud",
  "execProfiles.operations.maxResponseBytes": "Bytes máximos de respuesta",
  "execProfiles.operations.maxGenerationTokens": "Tokens máximos de generación",
  "execProfiles.operations.maxInFlight": "Operaciones simultáneas máximas",
  "execProfiles.progress.title": "Supervisión del progreso",
  "execProfiles.progress.hint":
    "Estos umbrales activan diagnóstico o escalado. No detienen trabajo legítimo por sí solos.",
  "execProfiles.progress.diagnoseAfter":
    "Diagnosticar tras puntos de control estancados",
  "execProfiles.progress.escalateAfter":
    "Escalar tras replanteamientos fallidos",
  "execProfiles.progress.observationTimeout":
    "Tiempo máximo de observación (s)",
  "execProfiles.autoStart.aria": "Política de inicio autónomo",
  "execProfiles.autoStart.title": "Política de inicio autónomo",
  "execProfiles.autoStart.hint":
    "Es una declaración de política, no autoridad. Core sigue requiriendo el plan congelado, la delegación y la aprobación de riesgo.",
  "execProfiles.autoStart.label":
    "Declarar el inicio autónomo elegible para las clases de riesgo seleccionadas",
  "execProfiles.editor.saving": "Guardando…",
  "execProfiles.editor.saveRevision": "Guardar revisión",
  "execProfiles.editor.create": "Crear perfil",
  "execProfiles.editor.close": "Cerrar editor",
  "execProfiles.editor.cancel": "Cancelar",
  "director.title": "Director",
  "director.description":
    "Operaciones del propietario, ruta y assurance, equipo de agentes compilado y proyección de la especificación congelada.",
  "director.refresh": "Actualizar",
  "director.updated": "Actualizado {date}",
  "director.loading": "Cargando el portfolio del propietario…",
  "director.error.portfolio": "No se pudo cargar el portfolio del Director.",
  "director.error.detail": "No se pudo cargar la proyección de la operación.",
  "director.empty.title": "Todavía no hay operaciones",
  "director.empty.description":
    "Envía un objetivo desde Home. El Director mostrará aquí la ruta, assurance, stack y agentes compilados.",
  "director.portfolio.title": "Portfolio del propietario",
  "director.portfolio.count": "{count} operación(es)",
  "director.portfolio.agents": "{count} participante(s)",
  "director.detail.loading": "Cargando la operación…",
  "director.detail.request": "Solicitud {id}",
  "director.detail.assurance": "Assurance {value}",
  "director.detail.profile": "{name} · revisión {revision}",
  "director.detail.project": "Proyecto",
  "director.detail.mode": "Modo",
  "director.detail.mechanism": "Mecanismo de decisión",
  "director.detail.plan": "Plan congelado",
  "director.detail.noPlan": "Todavía no hay plan congelado",
  "director.detail.reasons": "Por qué esta ruta",
  "director.detail.unknowns": "Incógnitas: {values}",
  "director.detail.emptyTitle": "Selecciona una operación",
  "director.detail.emptyDescription":
    "El detalle de la operación aparece aquí cuando Core devuelve su proyección.",
  "director.stack.title": "Perfil tecnológico",
  "director.stack.confidence": "Confianza {value}",
  "director.stack.languages": "Lenguajes",
  "director.stack.frameworks": "Frameworks",
  "director.stack.data": "Datos",
  "director.stack.tests": "Tests",
  "director.stack.browser": "Navegador",
  "director.stack.infra": "Infraestructura",
  "director.stack.none": "No detectado",
  "director.stack.evidence": "Evidencia: {values}",
  "director.agents.title": "Participantes compilados",
  "director.agents.count": "{count} asignación(es)",
  "director.table.agents": "Tabla de asignaciones de participantes",
  "director.table.specs": "Tabla de especificaciones",
  "director.agents.role": "Rol",
  "director.agents.specialization": "Especialización",
  "director.agents.countLabel": "Cantidad",
  "director.agents.access": "Acceso",
  "director.agents.tools": "Herramientas",
  "director.agents.readOnly": "Solo lectura",
  "director.agents.write": "Escritura y ejecución",
  "director.context.title": "Política de contexto",
  "director.context.compaction": "Compactación",
  "director.context.compactionValue":
    "Al {percent}% del contexto efectivo; como máximo {count} compactaciones consecutivas",
  "director.context.handoff": "Handoff",
  "director.context.handoffEnabled":
    "En un hito estable con verificación por probes",
  "director.context.handoffDisabled": "No configurado",
  "director.specs.title": "Proyección de especificación",
  "director.specs.count": "{count} unidad(es)",
  "director.specs.emptyTitle": "No hay especificación congelada",
  "director.specs.emptyDescription":
    "Un plan congelado expone sus unidades de trabajo aquí como proyección de la especificación.",
  "director.specs.unit": "Unidad",
  "director.specs.description": "Descripción",
  "director.specs.status": "Estado",
  "director.specs.paths": "Rutas permitidas",
  "director.triage.run": "Ejecutar triage semántico",
  "director.triage.running": "Evaluando…",
  "director.triage.success":
    "Triage semántico registrado. Core aplicó sus floors deterministas.",
  "director.triage.error":
    "El triage semántico falló. La proyección determinista se mantiene.",
  "director.semantic.title": "Evaluación semántica",
  "director.semantic.recommendation": "Recomendación",
  "director.semantic.usage": "Uso medido",
  "director.semantic.usageValue":
    "{input} entrada · {output} salida tokens · {cost} micros",
  "director.semantic.skills": "Skills necesarias",
  "director.semantic.none": "Ninguna registrada",
  "director.semantic.empty":
    "No hay evaluación semántica registrada. La ruta, assurance y stack actuales son solo evidencia determinista.",
  "request.repair.title": "Reparar desde este candidato",
  "request.repair.badge": "REPAIR_REQUIRED",
  "request.repair.description":
    "Inicia una nueva solicitud gobernada desde el candidato rechazado exacto. Las reparaciones R0 y R1 están disponibles para el operador autenticado; R2 y R3 requieren decisión del propietario o un charter delegado. La base del Proyecto avanza a este candidato.",
  "request.repair.open": "Reparar este candidato…",
  "request.repair.reason": "Contexto del operador para la reparación",
  "request.repair.confirm":
    "Confirmo el candidato exacto, el avance de la base del Proyecto y el objetivo de reparación acotado.",
  "request.repair.start": "Iniciar reparación",
  "request.repair.starting": "Iniciando reparación…",
  "request.repair.cancel": "Cancelar",
  "request.repair.error": "No se pudo iniciar la reparación.",
  "director.operation.title": "Operation manager",
  "director.operation.notRecorded": "No registrado",
  "director.operation.director": "Director",
  "director.operation.manager": "Operation Manager",
  "director.operation.priority": "Prioridad",
  "director.operation.worktree": "Política de worktree",
  "director.portfolio.priority": "Prioridad {priority}",
  "director.priority.label": "Prioridad de cola (0 máxima, 1000 mínima)",
  "director.priority.save": "Actualizar prioridad",
  "director.priority.help":
    "La prioridad ordena los inicios autónomos en cola. No evita la autoridad de Core ni el presupuesto de concurrencia derivado de recursos.",
  "director.priority.success": "Prioridad actualizada.",
  "director.priority.invalid": "La prioridad debe ser un entero de 0 a 1000.",
  "director.priority.error": "No se pudo actualizar la prioridad.",
  "director.scheduler.value":
    "Resource governor: {active} activas, {queued} en cola, capacidad {capacity} inicio(s). Los worktrees son por intento.",
  "nav.specs": "Especificaciones",
  "specs.title": "Tablero de especificaciones",
  "specs.description":
    "Especificaciones formales congeladas y su estado real derivado de Core. Los issues de GitHub son una proyección; Core sigue siendo la autoridad.",
  "specs.loading": "Cargando especificaciones congeladas",
  "specs.retry": "Reintentar",
  "specs.error.load": "No se pudo cargar el tablero de especificaciones.",
  "specs.error.detail": "No se pudo cargar el detalle de la especificación.",
  "specs.openDirector": "Abrir Director",
  "specs.empty.title": "Aún no hay especificaciones congeladas",
  "specs.empty.description":
    "Compila un WorkGraph y redacta una especificación formal para una solicitud FORMAL_SPEC en Director. Las revisiones congeladas aparecen aquí.",
  "specs.board.label": "Kanban de especificaciones congeladas",
  "specs.column.frozen": "Congelada",
  "specs.column.queued": "En cola",
  "specs.column.running": "Ejecutando",
  "specs.column.accepted": "Aceptada",
  "specs.column.blocked": "Bloqueada",
  "specs.column.cancelled": "Cancelada",
  "specs.card.revision": "Revisión {revision}",
  "specs.card.units": "{count} unidad(es)",
  "specs.assertion.acceptance": "Aceptación",
  "specs.assertion.negative": "Negativa",
  "specs.trace.check": "Check {check}",
  "specs.detail.identity": "Revisión {revision} · solicitud {request}",
  "specs.detail.specSha": "SHA-256 de la especificación",
  "specs.detail.graphSha": "SHA-256 del WorkGraph",
  "specs.detail.frozenAt": "Congelada el",
  "specs.detail.publication": "Proyección",
  "specs.publication.published": "Publicada",
  "specs.publication.local": "Tablero local",
  "specs.publication.failed": "Publicación fallida",
  "specs.publication.pending": "Publicando",
  "specs.publication.unpublished": "Sin publicar",
  "specs.publication.drifted": "Drift detectado",
  "specs.detail.units": "Unidades de trabajo",
  "specs.detail.dependsOn": "Depende de",
  "specs.detail.paths": "Rutas",
  "specs.detail.traceability": "Requisito → aserción → check",
  "specs.detail.traceabilityUnavailable":
    "El contenido congelado no está disponible; el digest almacenado sigue siendo la autoridad.",
  "specs.detail.issues": "Issues proyectados",
  "specs.detail.noIssues": "No hay una proyección de issues registrada.",
  "specs.detail.localOnly": "Solo local",
  "specs.refresh.action": "Actualizar proyección",
  "specs.refresh.inSync":
    "La proyección coincide con la especificación congelada.",
  "specs.refresh.drifted":
    "Drift detectado. Republica para restaurar la proyección; la especificación congelada no cambió.",
  "specs.refresh.error": "No se pudo actualizar la proyección.",
  "specs.publish.confirm":
    "Confirmo esta proyección autorizada a GitHub de la especificación congelada.",
  "specs.publish.confirmRequired":
    "Confirma la proyección a GitHub antes de publicar.",
  "specs.publish.action": "Publicar en GitHub",
  "specs.publish.done": "La proyección de issues en GitHub fue publicada.",
  "specs.publish.localAction": "Usar tablero local",
  "specs.publish.localDone": "La proyección al tablero local quedó registrada.",
  "specs.publish.error":
    "No se pudo publicar la proyección de la especificación.",
  "specs.publish.githubUnavailable":
    "Este proyecto no tiene un binding de GitHub. El tablero local sigue disponible.",
  "specs.detail.authorityNote":
    "Las ediciones y comentarios de issues son contexto del operador. No pueden modificar la especificación congelada ni aceptar trabajo.",
  "director.plan.title": "WorkGraph del Planner",
  "director.plan.compile": "Compilar plan",
  "director.plan.compiling": "Compilando plan",
  "director.plan.empty": "No hay un WorkGraph registrado para esta solicitud.",
  "director.plan.units": "{count} unidad(es)",
  "director.plan.order": "Orden",
  "director.plan.graphSha": "SHA-256 del grafo",
  "director.plan.success":
    "El WorkGraph del Planner fue validado y registrado.",
  "director.plan.error": "No se pudo compilar el WorkGraph del Planner.",
  "director.plan.assessmentRequired":
    "Se requiere la evaluación del Lead antes de que Core pueda compilar un WorkGraph del Planner. Ejecuta la evaluación para que Core registre el plan del Lead congelado y el ActionSpec.",
  "director.plan.leadPlanRequired":
    "La evaluación del Lead está registrada, pero su plan congelado no está disponible. Ejecuta la evaluación para que Core congele el plan y el ActionSpec.",
  "director.plan.actionSpecRequired":
    "El plan del Lead está congelado, pero falta su ActionSpec ejecutable. Core no compilará un WorkGraph del Planner hasta reparar ese requisito.",
  "director.plan.runAssessment": "Ejecutar evaluación",
  "director.plan.assessing": "Evaluando…",
  "director.plan.assessmentSuccess":
    "Core registró la evaluación del Lead. Compilar plan estará disponible cuando el plan del Lead esté congelado.",
  "director.plan.assessmentError":
    "No se pudo ejecutar la evaluación del Lead. La proyección determinista se mantiene.",
  "director.plan.frozen":
    "Una especificación vincula este plan. Un cambio material requiere una nueva solicitud o revisión de especificación.",
  "director.planning.title": "Revisión del plan",
  "director.planning.empty":
    "Todavía no hay artefactos de planificación registrados.",
  "director.planning.staleBadge": "Revisión obsoleta",
  "director.planning.staleReview":
    "La revisión registrada del plan no vincula la revisión actual. Compila o recompila el plan actual y revisa esa revisión exacta; la decisión anterior no es evidencia vigente.",
  "director.preparation.title": "Preparación del plan",
  "director.preparation.autopilot":
    "El autopilot posee estos pasos deterministas en Core. Esta vista se refresca mientras la preparación está incompleta; la preparación mostrada es la última proyección confirmada por Core.",
  "director.preparation.artifacts": "Artefactos del plan",
  "director.preparation.participants": "Participantes",
  "director.preparation.review": "Revisión del plan",
  "director.preparation.environment": "Plan de entorno",
  "director.preparation.prepared": "Preparado",
  "director.preparation.missing": "Falta: {values}",
  "director.preparation.notRequired": "No requerido",
  "director.preparation.incomplete": "Incompleto",
  "director.preparation.notRecorded": "No registrado",
  "director.preparation.approved": "Aprobada",
  "director.preparation.loading": "Esperando la preparación de Core",
  "director.preparation.unavailable": "No disponible",
  "director.preparation.blockers": "{count} bloqueo(s)",
  "director.preparation.planningReady":
    "Core informa de que los materiales del plan y la revisión están listos.",
  "director.preparation.planningNotReady":
    "Core aún no informa de preparación del plan. Los hechos faltantes o bloqueados de arriba provienen de Core.",
  "director.preparation.phase.preparing":
    "Core está preparando los pasos deterministas de planificación. La preparación de abajo es la última proyección confirmada por Core.",
  "director.preparation.phase.waitingOwner":
    "Core espera la decisión del owner sobre el plan. El polling se pausa mientras la solicitud espera; una aprobación registrada en otra pestaña o dispositivo se observa al recuperar el foco o al pulsar Actualizar.",
  "director.preparation.phase.reviewRejected":
    "La revisión del plan fue rechazada o solicitó cambios. Se requiere una nueva decisión exacta del owner o una recompilación; Core no la autoaprueba.",
  "director.preparation.phase.recoverableFailure":
    "Core informó de una preparación bloqueada o fallida. Inspecciona el bloqueo de abajo; esta vista no reintenta automáticamente una acción de pago o con efectos externos.",
  "director.preparation.phase.executing":
    "Core informa de ejecución. La preparación del plan ya no es el paso activo.",
  "director.preparation.phase.terminal":
    "Core informa de un estado terminal. La preparación y el polling se detienen; abre la Campaña o el historial de la solicitud para consultar el resultado registrado.",
  "director.preparation.operationInconsistent":
    "Core informa de una operación en ejecución sin una Campaña autoritativa ni una solicitud en EXECUTING. Esta vista lo trata como inconsistencia, no como ejecución; actualiza cuando Core reconcilie la operación.",
  "director.preparation.startNotObserved":
    "Core informó de una operación en cola o iniciando, pero no se observó Campaña ni solicitud en EXECUTING. El polling automático se detuvo; pulsa Actualizar para releer. Esta observación no cancela ni detiene la solicitud, y la telemetría de inicio no es autoridad de Campaña.",
  "director.preparation.pollingPaused":
    "Core no responde a las lecturas de preparación. El refresco automático se pausó tras fallos repetidos; se conserva la última proyección confirmada. Pulsa Actualizar para reintentar.",
  "director.preparation.startBoundary":
    "La preparación del plan y del entorno no es el inicio de una Campaña. Core realiza la transacción de inicio y el estado de Campaña por separado.",
  "director.preparation.staleReview":
    "Obsoleta para la revisión actual del plan",
  "director.preparation.environmentBoundary":
    "Core requiere un plan de entorno congelado antes de aprobar o iniciar (ENVIRONMENT_PLAN_REQUIRED).",
  "director.planning.lane": "Carril de planificación",
  "director.planning.workflow": "Estado del flujo",
  "director.planning.revision": "Revisión del plan",
  "director.planning.hash": "SHA-256 del plan",
  "director.planning.principal": "Principal revisor",
  "director.planning.points": "Puntos de autonomía",
  "director.planning.missing": "Faltan artefactos requeridos: {values}.",
  "director.planning.participantIncompleteTitle":
    "Plan de participantes incompleto",
  "director.planning.participantMissing":
    "El plan de participantes no está registrado. Usa Registrar plan de participantes antes de aprobar.",
  "director.planning.participantIncomplete":
    "El plan de participantes no coincide con el plan de revisores congelado: {values}.",
  "director.planning.participantAssignments":
    "asignaciones de roles de revisor",
  "director.planning.reviewPending":
    "La revisión del plan espera una decisión autenticada del owner. Aprueba, solicita cambios o rechaza la revisión exacta del plan.",
  "director.planning.reviewNotApproved":
    "La última revisión del plan es {status}. Aprueba una nueva revisión exacta antes de que el plan pueda iniciar.",
  "director.planning.reviewRevisit":
    "La revisión vigente es {status}. Una nueva decisión autenticada sobre esta misma revisión es una decisión nueva y efectiva; no recompila el plan ni autoaprueba, y Core revalida el inicio.",
  "director.planning.revisitRationaleHelp":
    "Introduce una justificación nueva; no se reutiliza la de la decisión anterior.",
  "director.planning.rationale": "Justificación de la revisión: {value}",
  "director.planning.reviewRationale": "Justificación de la revisión",
  "director.planning.rationaleRequired":
    "Escribe una justificación antes de revisar el plan.",
  "director.planning.approve": "Aprobar plan",
  "director.planning.requestChanges": "Solicitar cambios",
  "director.planning.reject": "Rechazar plan",
  "director.planning.reviewSuccess": "La revisión del plan fue registrada.",
  "director.planning.reviewError": "No se pudo registrar la revisión del plan.",
  "director.planning.reviewRecordedEnvironmentBlocked":
    "La decisión del owner quedó registrada. El Lead rechazó el plan de entorno y Core lo marcó como bloqueado, así que la preparación no continuó. Revisa los bloqueos o recompila el entorno en Director; esta página no reinicia la ejecución.",
  "director.planning.reviewNotConfirmed":
    "Core no confirmó que la decisión quedara registrada para esta revisión del plan. La solicitud se actualizó; revisa el estado del plan antes de decidir de nuevo.",
  "director.planning.reviewRecordedPreparationPending":
    "La decisión del owner quedó registrada, pero la preparación no terminó: {detail} Actualiza el estado de la solicitud para ver lo que Core registró; esta página no reinicia la ejecución.",
  "director.planning.decisionRecordedRefresh":
    "Core registró esta decisión. Actualiza el estado de la solicitud para ver la preparación actualizada.",
  "director.planning.refreshState": "Actualizar estado",
  "director.planning.error":
    "No se pudieron cargar los artefactos de planificación.",
  "director.planning.stack": "Stack",
  "director.planning.architecture": "Arquitectura",
  "director.planning.components": "componente(s)",
  "director.planning.documentation": "Documentación",
  "director.planning.requiredDocs": "documento(s) requerido(s)",
  "director.planning.skills": "Packs de habilidades",
  "director.planning.dod": "Definición de terminado",
  "director.planning.checks": "verificación(es)",
  "director.planning.openspec": "Cambio OpenSpec",
  "director.findings.title": "Hallazgos del revisor",
  "director.findings.open": "{count} abiertos",
  "director.findings.empty":
    "No hay hallazgos del revisor registrados para esta solicitud.",
  "director.findings.reviewer": "Revisor: {value}",
  "director.findings.evidence": "Evidencia: {value}",
  "director.findings.select": "Hallazgo",
  "director.findings.selectPlaceholder": "Selecciona un hallazgo abierto",
  "director.findings.evidenceLabel":
    "Referencias de evidencia (una por línea o separadas por comas)",
  "director.findings.ownerDecision":
    "Referencia de decisión del owner (solo refutación)",
  "director.findings.ownerDecisionHelp":
    "Obligatoria para una refutación. Usa el id de una decisión del owner resuelta para esta solicitud.",
  "director.findings.resolve": "Resolver hallazgo",
  "director.findings.refute": "Refutar hallazgo",
  "director.findings.evidenceRequired":
    "Ingresa al menos una referencia de evidencia.",
  "director.findings.ownerDecisionRequired":
    "Una refutación requiere una referencia de decisión del owner.",
  "director.findings.success": "La disposición del hallazgo fue registrada.",
  "director.findings.error":
    "No se pudo registrar la disposición del hallazgo.",
  "director.spec.title": "Especificación formal",
  "director.spec.author": "Redactar especificación",
  "director.spec.authoring": "Redactando especificación",
  "director.spec.freeze": "Congelar especificación",
  "director.spec.freezing": "Congelando especificación",
  "director.spec.draft": "Borrador de revisión {revision}",
  "director.spec.frozen": "Revisión congelada {revision}",
  "director.spec.success":
    "El borrador de revisión {revision} del Spec Manager fue registrado.",
  "director.spec.error": "No se pudo redactar la especificación formal.",
  "director.spec.freezeSuccess":
    "La especificación fue congelada con identidades exactas.",
  "director.spec.freezeError": "No se pudo congelar la especificación.",
  "director.spec.empty": "No hay borrador ni revisión congelada registrada.",
  "director.spec.notRequired":
    "El Spec Manager aplica solo a solicitudes FORMAL_SPEC. Esta ruta no requiere una especificación formal.",
  "director.spec.openBoard": "Abrir tablero de especificaciones",
  "director.spec.frozenNotice":
    "La revisión congelada {revision} es la autoridad. Redactar crea una nueva revisión borrador; no modifica el registro congelado.",
  "nav.skills": "Habilidades",
  "knowledge.title": "Conocimiento y habilidades",
  "knowledge.description":
    "El Explorer de solo lectura inventaría los manifiestos del repositorio. El Librarian solo consulta Context7 cuando una librería nombrada está evidenciada por la solicitud y aún no está fijada. La habilidad temporal es de solo lectura y por operación.",
  "knowledge.loading": "Cargando conocimiento y habilidades",
  "knowledge.retry": "Reintentar",
  "knowledge.error.load": "No se pudo cargar la proyección de conocimiento.",
  "knowledge.explorer.title": "Evidencia del Explorer",
  "knowledge.explorer.manifests": "Manifiestos: {manifests}",
  "knowledge.explorer.libraries": "Librerías: {libraries}",
  "knowledge.explorer.none": "no detectadas",
  "knowledge.gap.description":
    "Nombra una librería requerida por el objetivo o por las necesidades semánticas y que no esté fijada en el repositorio. Core decide si existe un gap de conocimiento determinista.",
  "knowledge.gap.library": "Librería",
  "knowledge.gap.query": "Consulta de documentación",
  "knowledge.gap.queryPlaceholder":
    "ej. formato con zona horaria para exportar RFC 5545",
  "knowledge.gap.action": "Investigar con Context7",
  "knowledge.gap.required": "Se requieren una librería y una consulta.",
  "knowledge.research.done": "El KnowledgePack de Context7 fue registrado.",
  "knowledge.research.error": "No se pudo completar la investigación.",
  "knowledge.pack.digest": "digest {digest}",
  "knowledge.pack.openSource": "Abrir fuente",
  "knowledge.readOnly":
    "Evidencia externa de solo lectura. No puede conceder herramientas, ampliar alcance ni aceptar trabajo.",
  "knowledge.skill.scope": "Alcance de la habilidad",
  "knowledge.skill.status": "Estado",
  "knowledge.skill.uses": "Usos exitosos / fallidos",
  "knowledge.use.evidence": "Evidencia de uso",
  "knowledge.use.successAction": "Registrar uso exitoso",
  "knowledge.use.failureAction": "Registrar uso fallido",
  "knowledge.use.success": "El uso exitoso fue registrado.",
  "knowledge.use.failure": "El uso fallido fue registrado.",
  "knowledge.use.error": "No se pudo registrar el uso.",
  "knowledge.use.evidenceRequired":
    "Se requiere evidencia para registrar un uso.",
  "knowledge.license.label": "Licencia upstream revisada",
  "knowledge.license.action": "Registrar revisión de licencia",
  "knowledge.license.done": "La revisión de licencia fue registrada.",
  "knowledge.license.error": "No se pudo registrar la revisión de licencia.",
  "knowledge.license.required": "Se requiere la licencia upstream.",
  "knowledge.openRegistry": "Abrir registro de habilidades",
  "skills.title": "Registro de habilidades",
  "skills.description":
    "Habilidades de solo lectura temporales, de proyecto y globales. La promoción requiere evidencia de uso, licencia revisada y, para GLOBAL, una decisión explícita del owner. La revisión semanal es obligatoria.",
  "skills.loading": "Cargando habilidades",
  "skills.retry": "Reintentar",
  "skills.error.load": "No se pudo cargar el registro de habilidades.",
  "skills.error.action": "Falló la acción sobre la habilidad.",
  "skills.empty.title": "No hay habilidades registradas",
  "skills.empty.description":
    "Investiga un gap desde una operación del Director para crear una habilidad temporal de Context7.",
  "skills.source": "fuente",
  "skills.reviewDue": "Revisión semanal pendiente",
  "skills.uses": "Usos exitosos / fallidos",
  "skills.license.label": "Licencia",
  "skills.license.input": "Licencia upstream revisada",
  "skills.license.action": "Registrar revisión",
  "skills.license.done": "La revisión de licencia fue registrada.",
  "skills.license.required": "Se requiere la licencia upstream.",
  "skills.nextReview": "Próxima revisión semanal",
  "skills.notScheduled": "no programada",
  "skills.expires": "Expiración",
  "skills.review.action": "Revisión semanal",
  "skills.review.done": "La revisión semanal fue registrada.",
  "skills.promote.project": "Promover a PROJECT",
  "skills.promote.projectDone": "La habilidad fue promovida a PROJECT.",
  "skills.promote.global": "Promover a GLOBAL",
  "skills.promote.globalDone":
    "La habilidad fue promovida a GLOBAL por el owner.",
  "skills.promote.owner": "Soy el owner y apruebo la promoción GLOBAL",
  "skills.revoke.reason": "Motivo de revocación",
  "skills.revoke.action": "Revocar",
  "skills.revoke.required": "Se requiere un motivo de revocación.",
  "skills.revoke.done": "La habilidad fue revocada.",
  "skills.refresh.title": "Paquetes de conocimiento tecnológico",
  "skills.refresh.description":
    "Core comprueba las fechas de revisión de los paquetes persistidos y curados. Un paquete obsoleto o ausente bloquea la planificación FORMAL_SPEC; este control solo ejecuta la pasada determinista de actualización.",
  "skills.refresh.action": "Ejecutar actualización",
  "skills.refresh.interval": "Intervalo de actualización",
  "skills.refresh.hours": "{hours} h",
  "skills.refresh.lastRun": "Última pasada",
  "skills.refresh.nextRun": "Próxima pasada",
  "skills.refresh.never": "aún no ejecutada",
  "skills.refresh.notScheduled": "no programada",
  "skills.refresh.due": "Pendientes o actualizables",
  "skills.refresh.blocked": "Bloqueantes",
  "skills.refresh.nextWindow": "Próxima ventana de escaneo",
  "skills.refresh.nextWindowValue": "{checked} de {total}",
  "skills.refresh.nextWindowDeferred": "Proyectos fuera de la próxima ventana",
  "skills.refresh.nextWindowNote":
    "La próxima pasada escaneará {checked} de {total} proyectos; {skipped} quedarán diferidos.",
  "skills.refresh.lastPassProjects":
    "La última pasada completada escaneó {checked} de {total} proyectos; {skipped} diferidos.",
  "skills.refresh.sourceOnly": "Solo fuente; se requiere revisión de contenido",
  "skills.refresh.reviewAfter": "revisar después de {date}",
  "skills.refresh.allFresh": "Los {count} paquetes comprobados están vigentes.",
  "skills.refresh.lastOutcome":
    "Último resultado: {queued} en cola, {blocked} bloqueados.",
  "skills.refresh.truncated":
    "Solo se muestran las primeras 256 tecnologías; la lista está acotada.",
  "skills.refresh.unavailable":
    "El estado de actualización no está disponible porque el planificador no se inició en este proceso.",
  "skills.refresh.done":
    "Actualización completada: {queued} en cola, {blocked} bloqueados.",
  "cheapOps.title": "Interpretación de evidencia",
  "cheapOps.authority": "OBSERVATION_ONLY — nunca el Gate",
  "cheapOps.description":
    "Resumen determinista de bajo costo de los recibos del verificador y revisores. No puede aprobar, fallar, reparar ni aceptar un candidato; el Quality Gate sigue siendo la autoridad.",
  "cheapOps.action": "Interpretar evidencia",
  "cheapOps.working": "Interpretando",
  "cheapOps.error": "No se pudo cargar la interpretación.",
  "cheapOps.authorityLabel": "Autoridad",
  "cheapOps.reviewers": "Recibos de revisores",
  "cheapOps.verifier": "Verificador",
  "cheapOps.recorded": "registrado",
  "cheapOps.missing": "faltante",
  "cheapOps.gate": "Resultado del Gate",
  "cheapOps.pending": "pendiente",
  "director.participants.record": "Registrar plan de participantes",
  "director.participants.recording": "Registrando plan de participantes",
  "director.participants.success":
    "El plan determinista de participantes fue registrado.",
  "director.participants.error":
    "No se pudo registrar el plan de participantes.",
  "director.participants.reviewers": "Revisores independientes",
  "director.participants.independentReceiptsLabel": "Recibos independientes",
  "director.participants.requiredRoles": "Roles de revisión requeridos",
  "director.participants.workGraphNotPlannedTitle": "Planner pendiente.",
  "director.participants.workGraphNotPlanned":
    "No hay un WorkGraph validado del Planner, así que participantes, unidades y start de Campaign quedan bloqueados hasta que Core lo planifique y valide.",

  "director.participants.plannerPendingTitle": "Plan del Planner pendiente.",
  "director.participants.plannerPending":
    "Existe un WorkGraph validado pero Core aún no pudo compilar el participant plan. Abajo se muestra el problema causal; no se inventa unidad ni start de Campaign.",
  "director.participants.unassigned": "Sin asignar",
  "director.participants.noRoles":
    "No hay roles de revisión registrados para esta ruta.",
  "director.participants.independentReceipts":
    "{count} de {required} recibos de revisión independientes registrados",
  "director.participants.receiptStatus": "{result} · {evidence}",
  "director.participants.receiptMissing": "Sin recibo",
  "director.participants.planMismatch":
    "El plan de revisión congelado no vincula los roles requeridos con principals. La aceptación queda bloqueada hasta que Core registre un conjunto exacto de asignaciones.",
  "director.reviewerRole.FUNCTIONAL": "Funcional",
  "director.reviewerRole.ARCHITECTURE": "Arquitectura",
  "director.reviewerRole.CODE_QUALITY": "Calidad de código",
  "director.reviewerRole.SECURITY": "Seguridad",
  "director.reviewerRole.TESTING": "Pruebas y trazabilidad",
  "director.reviewerRole.OPERABILITY": "Operabilidad y rendimiento",
  "director.participants.unitRouting": "Enrutamiento por unidad",
  "evidence.gate.reviewers":
    "{count} recibo(s) de revisores independientes agregados",
  "nav.licenses": "Licencias",
  "licenses.title": "Licencias, identidad y evidencia",
  "licenses.description":
    "Decisiones exactas del Lead bajo la delegación del Owner. Ninguna licencia se aprueba por nombre o familia; cada permiso queda atado a la identidad, evidencia, contexto de uso y revisión exactos.",
  "licenses.retry": "Reintentar",
  "licenses.loading": "Cargando decisiones de licencia",
  "licenses.error": "No se pudieron cargar las decisiones de licencia.",
  "licenses.project": "Proyecto",
  "licenses.pin": "Fuente fijada",
  "licenses.useContext": "Contexto de uso",
  "licenses.sourceProof": "Prueba de origen",
  "licenses.review.error": "La acción de revisión exacta falló.",
  "licenses.review.emptyDescription":
    "Crea una solicitud de intake para este proyecto antes de revisar una decisión exacta de licencia.",
  "licenses.review.emptyTitle": "Sin solicitud",
  "licenses.review.paid": "pago requerido: denegado",
  "licenses.review.delegationRequired":
    "Aprueba la delegación del Owner para habilitar la revisión.",
  "licenses.review.required":
    "Se requiere una delegación del Owner aprobada antes de la revisión.",
  "licenses.review.recorded": "Decisión exacta registrada.",
  "licenses.review.record": "Registrar decisión exacta",
  "licenses.review.available": "Revisión del Lead registrada.",
  "licenses.review.run": "Ejecutar revisión del Lead (llamada al modelo)",
  "licenses.review.request": "Solicitud",
  "licenses.review.title": "Revisión exacta de licencia y evidencia",
  "licenses.stage": "Etapa",
  "licenses.expiry": "Caducidad",
  "licenses.reason": "Motivo",
  "licenses.revoke": "Revocar",
  "licenses.identity": "Identidad",
  "licenses.license": "Licencia",
  "licenses.branch": "Rama elegida",
  "licenses.obligations": "Obligaciones",
  "licenses.documentation.licensingFact":
    "Hecho de licencia (seleccionado por el Lead)",
  "licenses.documentation.derivedText": "Texto exacto derivado",
  "licenses.documentation.directText": "selección directa de texto",
  "licenses.documentation.modelSelection":
    "Selección cruda del modelo (sólo auditoría)",
  "licenses.documentation.derivation": "Derivación",
  "licenses.evidence.title": "Procedencia de la evidencia de licencia",
  "licenses.evidence.facts": "Hechos de licencia",
  "licenses.evidence.texts": "Textos exactos de licencia",
  "licenses.evidence.atom": "Átomo",
  "licenses.evidence.path": "Ruta",
  "licenses.evidence.license": "Licencia",
  "licenses.evidence.purpose": "Propósito",
  "licenses.evidence.role": "Rol",
  "licenses.evidence.sha256": "SHA-256",
  "licenses.status": "Estado",
  "licenses.delegation.title": "Delegación del Owner",
  "licenses.delegation.create": "Crear delegación",
  "licenses.delegation.created":
    "Delegación registrada. Apruébala abajo para activarla.",
  "licenses.delegation.approve": "Aprobar delegación",
  "licenses.delegation.approved": "Delegación aprobada.",
  "licenses.delegation.revoked": "Delegación revocada.",
  "licenses.delegation.error": "La acción de delegación falló.",
  "licenses.delegation.emptyTitle": "Sin delegación de licencias",
  "licenses.delegation.emptyDescription":
    "Crea una delegación exacta del Owner para este Proyecto; un modelo o un chat no pueden crearla.",
  "licenses.decisions.title": "Decisiones del Lead",
  "licenses.decisions.emptyTitle": "Sin decisiones del Lead",
  "licenses.decisions.emptyDescription":
    "Una decisión aparece solo tras la revisión exacta de evidencia y la verificación de Core.",
  "licenses.decision.revoked": "Decisión revocada.",
  "nav.charter": "Charter del owner",
  "charter.title": "Charter del owner",
  "charter.description":
    "Delega ejecución, reparación y entrega por separado. Los asuntos reservados siguen siendo decisiones del owner; la autonomía de política nunca se delega.",
  "charter.loading": "Cargando charter del owner",
  "charter.retry": "Reintentar",
  "charter.error.load": "No se pudo cargar el charter del owner.",
  "charter.pending.title": "Decisiones pendientes del owner",
  "charter.pending.empty":
    "Ningún asunto reservado espera una decisión del owner.",
  "charter.deadline": "Fecha límite {date}",
  "charter.recommendation": "Recomendación: {value}",
  "charter.decisions.option": "Opción del owner",
  "charter.decisions.rationale": "Razonamiento del owner",
  "charter.decisions.resolve": "Resolver decisión",
  "charter.decisions.done": "La decisión del owner fue registrada.",
  "charter.decisions.error": "No se pudo resolver la decisión.",
  "charter.decisions.required": "Elige una opción y registra un razonamiento.",
  "charter.active.title": "Charters",
  "charter.active.emptyTitle": "Sin charter del owner",
  "charter.active.emptyDescription":
    "Sin charter aplica el comportamiento existente confirmado por el operador. Crea un charter para delegar autonomía acotada y reservar asuntos.",
  "charter.domains": "Dominios: {domains}",
  "charter.expires": "Expira {date}",
  "charter.flags":
    "Ejecución {execution} · Reparación {repair} · Entrega {delivery}",
  "charter.reserved": "Asuntos reservados: {matters}",
  "charter.revoke.reason": "Motivo de revocación",
  "charter.revoke.action": "Revocar charter",
  "charter.revoke.required": "Se requiere un motivo de revocación.",
  "charter.revoke.done": "El charter fue revocado.",
  "charter.revoke.error": "No se pudo revocar el charter.",
  "charter.create.title": "Crear charter",
  "charter.create.project": "Proyecto",
  "charter.create.domains": "Dominios (separados por coma)",
  "charter.create.risk": "Apetito de riesgo",
  "charter.create.expiry": "Expiración",
  "charter.create.execution": "Delegar autonomía de ejecución",
  "charter.create.repair": "Delegar autonomía de reparación",
  "charter.create.delivery": "Delegar autonomía de entrega",
  "charter.create.reserved": "Asuntos reservados",
  "charter.create.action": "Crear charter",
  "charter.create.done": "El charter del owner fue creado.",
  "charter.create.error": "No se pudo crear el charter.",
  "charter.create.required":
    "Proyecto, dominios y expiración son obligatorios.",
  "charter.create.note":
    "La autonomía de política nunca se delega. Un charter acota el comportamiento; no puede evitar la autorización de Core, el Quality Gate ni los asuntos reservados.",
  "charter.pending.createTitle": "Abrir una decisión reservada",
  "charter.pending.matter": "Asunto reservado",
  "charter.pending.risk": "Riesgo",
  "charter.pending.note": "Contexto de la decisión",
  "charter.pending.create": "Abrir decisión",
  "charter.pending.created": "La decisión reservada fue abierta.",
  "charter.pending.required": "Se requieren un proyecto y contexto.",
  "charter.pending.error": "No se pudo abrir la decisión reservada.",
  "charter.pending.createNote":
    "El owner puede abrir una decisión para un asunto reservado. La recomendación es siempre DENY hasta que el owner la resuelva.",
  "request.state.ASSESSED": "Evaluada",
  "request.assessed.callout":
    "La evaluación está registrada. Esta solicitud informativa o de auditoría no requiere un plan de ejecución y no puede modificar el repositorio.",
  "status.assessed": "Evaluada",
  "home.thread.state.ASSESSED":
    "La evaluación está completa; no se requiere un plan de ejecución.",
  "charter.decisions.choose": "Selecciona una opción del owner",
  "issues.delivery.state": "Entrega: {state}",
  "issues.delivery.pullRequest": "PR #{number}",
  "issues.delivery.merge": "Merge {sha}",
  "issues.delivery.retry": "Reintentar efecto en la incidencia",
  "issues.delivery.retrying": "Reintentando…",
  "issues.delivery.retried":
    "Core reintentó el efecto en la incidencia #{number}.",
  "issues.delivery.retryError":
    "No se pudo reintentar el efecto en la incidencia.",
  "linkedIssues.title": "Incidencias vinculadas",
  "linkedIssues.description":
    "Congeladas al crear la solicitud. El estado y los recibos de entrega provienen de Core; solo un merge puede completar una incidencia.",
  "linkedIssues.empty":
    "Esta solicitud no seleccionó una incidencia de GitHub, por lo que no hay un mapeo de entrega.",
  "linkedIssues.count": "{count} incidencia(s) vinculada(s)",
  "linkedIssues.rolePrimary": "Principal",
  "linkedIssues.roleRelated": "Relacionada",
  "linkedIssues.delivery": "Entrega",
  "linkedIssues.workUnit": "Unidad de trabajo",
  "linkedIssues.pullRequest": "Pull request",
  "linkedIssues.merge": "Merge",
  "linkedIssues.receipts": "Recibos de entrega ({count})",
  "linkedIssues.noReceipts":
    "No se ha registrado ningún efecto en la incidencia de GitHub.",
  "linkedIssues.event": "Evento",
  "linkedIssues.attempts": "intentos {count}",
  "linkedIssues.retry": "Reintentar",
  "linkedIssues.retrying": "Reintentando…",
  "linkedIssues.retryError": "Core no pudo reintentar este evento de entrega.",
  "delivery.title": "Entrega",
  "delivery.description":
    "Entrega por nivel de riesgo controlada por Core. El Gate ACCEPTED es necesario pero nunca suficiente: el candidato, head, política, checks y protección de rama exactos se releen inmediatamente antes de cualquier merge.",
  "delivery.loading": "Leyendo el estado de entrega…",
  "delivery.error": "Core no pudo leer el estado de entrega.",
  "delivery.retry": "Reintentar",
  "delivery.empty":
    "No se ha registrado ningún intento de entrega para este candidato.",
  "delivery.policy": "Política de entrega",
  "delivery.policyMissing":
    "No hay política de entrega. Añade una en los ajustes del Proyecto antes de entregar.",
  "delivery.policyDisabled": "Solo entrega manual",
  "delivery.policyEnabled": "Auto-merge por riesgo habilitado",
  "delivery.policyRevision": "Revisión {revision}",
  "delivery.risk": "Nivel de riesgo",
  "delivery.autoMerge": "Auto-merge",
  "delivery.autoMergeR0": "R0 automático",
  "delivery.autoMergeR1": "R1 automático con opt-in, charter y check posterior",
  "delivery.manualOnly": "R2, R3 y riesgo desconocido son solo manuales",
  "delivery.mergeMethod": "Método de merge",
  "delivery.postMergeCheck": "Check posterior al merge",
  "delivery.postMergeNotConfigured": "no configurado",
  "delivery.pullRequest": "Pull request",
  "delivery.noPullRequest": "No se ha abierto ningún pull request.",
  "delivery.checks": "Checks",
  "delivery.noChecks": "No hay una lectura de checks en vivo.",
  "delivery.protection": "Protección de rama",
  "delivery.protectionVerified":
    "Protección verificada con checks requeridos y sin force-push ni borrado.",
  "delivery.protectionUnverified": "La protección no está verificada.",
  "delivery.blockers": "Bloqueos",
  "delivery.noBlockers": "No hay bloqueos registrados.",
  "delivery.state": "Estado de entrega",
  "delivery.authorization": "Autorización",
  "delivery.mergeCommit": "Commit de merge",
  "delivery.mergedAt": "Mergeado el",
  "delivery.openPullRequest": "Abrir pull request",
  "delivery.deliver": "Entregar candidato",
  "delivery.delivering": "Entregando…",
  "delivery.manualConfirm": "Soy el owner y apruebo este merge exacto",
  "delivery.manualConfirmHint":
    "La entrega manual vuelve a leer candidato, Gate, política, checks y protección antes de escribir.",
  "delivery.openHint":
    "Core empuja el candidato exacto a su rama determinista, reutiliza un pull request abierto y nunca hace force-push.",
  "delivery.issueReceipts": "Recibos de issues",
  "delivery.noIssueReceipts": "No hay recibos de issues para este intento.",
  "delivery.incident": "Incidente de entrega",
  "delivery.noIncident": "No hay incidentes de entrega abiertos.",
  "delivery.incidentOpen":
    "El auto-merge está congelado hasta que el owner resuelva este incidente.",
  "delivery.manualRevertRequired":
    "Factory no revierte automáticamente. Abre un PR de reversión revisado, mergealo por la ruta protegida normal y regístralo aquí.",
  "delivery.revertPr": "Número del pull request de reversión",
  "delivery.revertSha": "SHA del commit de merge de reversión",
  "delivery.revertRationale": "Motivo de la reversión",
  "delivery.recordRevert": "Registrar reversión manual",
  "delivery.recordingRevert": "Registrando…",
  "delivery.revertRecorded": "Evidencia de reversión manual registrada.",
  "delivery.reverts": "Reversiones manuales",
  "delivery.noReverts": "No se ha registrado ninguna reversión manual.",
  "delivery.liveUnavailable":
    "La lectura en vivo de GitHub no está disponible: {detail}",
  "delivery.refresh": "Actualizar entrega",
  "delivery.gate": "Gate",
  "delivery.base": "Base",
  "delivery.expectedHead": "Head esperado",
  "delivery.candidate": "Candidato",
  "delivery.actionError": "Core bloqueó o falló la operación de entrega.",
  "delivery.opened": "Pull request abierto o reutilizado.",
  "delivery.mergedNotice":
    "Core registró el merge. Actualiza para ver los recibos finales de issues.",
  "delivery.freeze": "Congelación de entrega",
  "delivery.freezeDetail":
    "Un incidente abierto o el kill switch bloquean todo auto-merge de este Proyecto.",
  "deliveryPolicy.title": "Política de entrega",
  "deliveryPolicy.description":
    "Política de Proyecto append-only. R0 solo puede auto-mergear cuando la entrega por riesgo está habilitada; R1 también exige opt-in explícito, una concesión vigente del Owner Charter y un check posterior. R2/R3 y riesgo desconocido siguen siendo manuales.",
  "deliveryPolicy.loading": "Leyendo la política de entrega…",
  "deliveryPolicy.error":
    "Core no pudo leer la política de entrega del Proyecto.",
  "deliveryPolicy.unbound":
    "Vincula este Proyecto a un repositorio de GitHub antes de configurar la entrega.",
  "deliveryPolicy.enabled": "Habilitar entrega por nivel de riesgo",
  "deliveryPolicy.r1":
    "Permitir auto-merge R1 con una concesión coincidente del Owner Charter",
  "deliveryPolicy.mergeMethod": "Método de merge",
  "deliveryPolicy.squash": "Squash (obligatorio)",
  "deliveryPolicy.checks": "Checks requeridos",
  "deliveryPolicy.checksHint":
    "Nombres de check separados por comas que exige la protección de rama.",
  "deliveryPolicy.postMerge": "Check posterior al merge",
  "deliveryPolicy.postMergeHint":
    "Obligatorio para R1. Core lo ejecuta contra el commit de merge antes de completar la entrega.",
  "deliveryPolicy.timeout": "Timeout posterior al merge (segundos)",
  "deliveryPolicy.killSwitch": "Activar el kill switch de entrega del Proyecto",
  "deliveryPolicy.save": "Añadir revisión de política",
  "deliveryPolicy.saving": "Guardando…",
  "deliveryPolicy.saved": "Revisión de política de entrega añadida.",
  "deliveryPolicy.currentRevision": "Revisión actual {revision}",
  "deliveryPolicy.noPolicy": "Todavía no existe ninguna revisión de política.",
  "deliveryPolicy.manualBase": "Bases manuales",
  "deliveryPolicy.expiresAt": "Caducidad (RFC3339, opcional)",
  "deliveryPolicy.ownerOnly":
    "Solo una operación autenticada del owner puede añadir una revisión de política.",
  "deliveryPolicy.manualBases": "Ramas base manuales",
  "deliveryPolicy.manualBasesHint":
    "Ramas protegidas separadas por comas permitidas para entrega manual. La rama protegida por defecto siempre está disponible.",
  "delivery.baseBranch": "Rama base",
  "delivery.salvage": "Origen final de salvamento",
  "delivery.salvageR0":
    "El salvamento por estancamiento R0 es elegible para el Gate y la política R0 ordinarios.",
  "delivery.salvageReviewRequired":
    "El salvamento por estancamiento R1/R2/R3 requiere revisión humana autenticada del origen final y la evidencia. Nunca se auto-mergea.",
  "common.yes": "Sí",
  "common.no": "No",
  "common.cancel": "Cancelar",
  "settings.tabs.agents": "Agentes",
  "settings.description.agents":
    "Configura la ruta, los límites, el fallback y la prueba de capacidad de cada rol, además de las políticas de runtime y del supervisor de operación. Core posee las definiciones de rol y la autoridad.",
  "agentRoles.title": "Roles de agente y políticas",
  "agentRoles.description":
    "Inspecciona y configura cada rol canónico y las políticas de runtime y supervisor. Cada valor efectivo muestra su fuente; la autoridad y los tool packs siguen siendo propiedad del código.",
  "agentRoles.loading": "Leyendo roles de agente…",
  "agentRoles.unavailableTitle": "Configuración de agentes no disponible",
  "agentRoles.refresh": "Actualizar",
  "agentRoles.meta.roles": "{count} roles",
  "agentRoles.meta.fetched": "Cargado {date}",
  "agentRoles.error.stale":
    "La configuración de agentes puede estar desactualizada. {error}",
  "agentRoles.error.typed": "Core devolvió HTTP {status} ({code}): {message}",
  "agentRoles.error.unknown": "Falló la petición de configuración de agentes.",
  "agentRoles.emptyTitle": "Core no devolvió roles de agente",
  "agentRoles.emptyDescription":
    "Core devolvió un registro de roles vacío. Office no infiere ningún rol ni política.",
  "agentRoles.state.enabled": "Habilitado",
  "agentRoles.state.disabled": "Deshabilitado",
  "agentRoles.state.usingDefault": "Usando el default",
  "agentRoles.state.override": "Override explícito",
  "agentRoles.state.executable": "Ejecutable",
  "agentRoles.state.blocked": "Bloqueado",
  "agentRoles.state.notConfigured": "Sin configurar",
  "agentRoles.source.EXPLICIT": "Explícito",
  "agentRoles.source.DEFAULT": "Default",
  "agentRoles.source.SEEDED_DEFAULT": "Default sembrado",
  "agentRoles.source.POLICY_CEILING": "Techo de política",
  "agentRoles.source.MODEL_CAPABILITY": "Capacidad del modelo",
  "agentRoles.source.ROLE_DEFINITION": "Definición de rol",
  "agentRoles.capability.UNVERIFIED": "Sin verificar",
  "agentRoles.capability.VERIFIED": "Verificado",
  "agentRoles.capability.PARTIAL": "Parcial",
  "agentRoles.capability.FAILED": "Fallido",
  "agentRoles.concurrency.ROLE": "Límite del rol",
  "agentRoles.concurrency.IMPLEMENTER_POLICY": "Política de implementadores",
  "agentRoles.concurrency.REVIEWER_POLICY": "Política de revisores",
  "agentRoles.thinking.default": "Por defecto",
  "agentRoles.thinking.low": "Bajo",
  "agentRoles.thinking.medium": "Medio",
  "agentRoles.thinking.high": "Alto",
  "agentRoles.matrix.caption": "Matriz de configuración de roles de agente",
  "agentRoles.matrix.role": "Rol",
  "agentRoles.matrix.state": "Estado",
  "agentRoles.matrix.route": "Proveedor / modelo",
  "agentRoles.matrix.limits": "Límites",
  "agentRoles.matrix.runtime": "Runtime",
  "agentRoles.matrix.fallback": "Fallback",
  "agentRoles.matrix.toolPack": "Tool pack",
  "agentRoles.matrix.capability": "Capacidad",
  "agentRoles.matrix.actions": "Acciones",
  "agentRoles.matrix.editing": "Editando",
  "agentRoles.matrix.blockerCount": "{count} bloqueo(s)",
  "agentRoles.matrix.noBlockers": "Sin bloqueos",
  "agentRoles.matrix.thinking": "Thinking: {thinking}",
  "agentRoles.matrix.tokenLimits": "{input} entrada / {output} salida",
  "agentRoles.matrix.limitUnits": "Timeout {timeout}s · {retries} reintentos",
  "agentRoles.matrix.concurrency": "Efectiva {effective} de {configured}",
  "agentRoles.matrix.lastProbe": "Última prueba {date}",
  "agentRoles.matrix.neverProbed": "Nunca probado",
  "agentRoles.matrix.edit": "Editar",
  "agentRoles.matrix.readOnly": "Solo lectura",
  "agentRoles.matrix.sourceNote":
    "Las fuentes de habilitado, default, proveedor, modelo, thinking, tokens, timeout, reintentos, concurrencia, fallback y tool pack provienen de la proyección de roles de Core. Los tool packs y la autoridad son propiedad del código.",
  "agentRoles.editor.revision": "Revisión {revision}",
  "agentRoles.editor.currentUpdated": "Revisión actual actualizada",
  "agentRoles.editor.defaultRevision": "Revisión default",
  "agentRoles.editor.defaultValues": "Valores de la ruta default",
  "agentRoles.editor.defaultHint":
    "Restablecer devuelve exactamente esta revisión. La edición de la ruta default no se expone en este slice.",
  "agentRoles.editor.effectiveMaxConcurrency": "Concurrencia máxima efectiva",
  "agentRoles.editor.effectiveValue": "Efectivo: {value}",
  "agentRoles.editor.stale":
    "Otro operador cambió esta revisión. Recarga la revisión actual exacta antes de guardar.",
  "agentRoles.editor.reload": "Recargar revisión actual",
  "agentRoles.editor.definition.aria": "Definición de rol propiedad del código",
  "agentRoles.definition.aria": "Definición de rol propiedad del código",
  "agentRoles.definition.title": "Definición propiedad del código",
  "agentRoles.definition.readOnly": "Solo lectura",
  "agentRoles.definition.description":
    "Core compila la clase de rol, la autoridad, las capacidades requeridas y los tool packs. La API de configuración no puede ampliarlos.",
  "agentRoles.definition.class": "Clase de rol",
  "agentRoles.definition.readOnlyRole": "Rol de solo lectura",
  "agentRoles.definition.writesArtifacts": "Escribe artefactos",
  "agentRoles.definition.structuredOutput": "Requiere salida estructurada",
  "agentRoles.definition.toolCalls": "Requiere tool calls",
  "agentRoles.definition.allowedToolPacks": "Tool packs permitidos",
  "agentRoles.definition.defaultToolPack": "Tool pack por defecto",
  "agentRoles.editor.routeLegend": "Ruta",
  "agentRoles.route.enabled": "Habilitado",
  "agentRoles.route.enabledHelp":
    "Un rol deshabilitado nunca despacha. Habilitarlo requiere una capacidad declarada y verificada.",
  "agentRoles.route.provider": "Proveedor",
  "agentRoles.route.model": "Modelo",
  "agentRoles.route.thinking": "Thinking",
  "agentRoles.route.baseUrl": "URL base",
  "agentRoles.route.selectProvider": "Selecciona un proveedor",
  "agentRoles.route.selectModel": "Selecciona un modelo",
  "agentRoles.editor.limitsLegend":
    "Límites de tokens, timeout, reintentos y concurrencia",
  "agentRoles.editor.limitsHelp":
    "Límites visibles de liveness y de petición; no son topes de productividad. El valor efectivo es el más estricto entre la configuración, la política de runtime y la capacidad verificada del modelo.",
  "agentRoles.route.maxInputTokens": "Máx. tokens de entrada",
  "agentRoles.route.maxOutputTokens": "Máx. tokens de salida",
  "agentRoles.route.timeoutSeconds": "Timeout (segundos)",
  "agentRoles.route.maxRetries": "Máx. reintentos",
  "agentRoles.route.maxConcurrency": "Máx. concurrencia",
  "agentRoles.editor.fallbackLegend": "Fallback",
  "agentRoles.fallback.policy": "Política de fallback",
  "agentRoles.fallback.failClosed": "Fallo cerrado",
  "agentRoles.fallback.declared": "Ruta declarada",
  "agentRoles.fallback.perRoleDeclared": "Declarada por rol",
  "agentRoles.fallback.provider": "Proveedor de fallback",
  "agentRoles.fallback.model": "Modelo de fallback",
  "agentRoles.fallback.thinking": "Thinking de fallback",
  "agentRoles.editor.toolPack": "Tool pack",
  "agentRoles.editor.toolPackReason":
    "Propiedad de la definición de rol. La configuración no puede seleccionar ni ampliar un tool pack.",
  "agentRoles.editor.allowedPacks": "Packs permitidos: {packs}",
  "agentRoles.editor.probeHint":
    "Estado de capacidad: {state}. Una capacidad requerida sin verificar bloquea el despacho con ROLE_CAPABILITY_UNVERIFIED.",
  "agentRoles.editor.confirmDisable":
    "Deshabilitar este rol detiene todo despacho futuro en esta ruta. La revisión actual permanece en auditoría. Confirma la deshabilitación.",
  "agentRoles.editor.confirmDisableAction": "Deshabilitar rol y guardar",
  "agentRoles.editor.save": "Guardar revisión",
  "agentRoles.editor.saving": "Guardando…",
  "agentRoles.editor.saved": "Revisión de rol {revision} guardada.",
  "agentRoles.editor.reset": "Restablecer al default",
  "agentRoles.editor.resetUnavailable": "Ya usa la revisión default.",
  "agentRoles.editor.resetHelp":
    "Restablecer descarta el override explícito y usa la revisión default actual.",
  "agentRoles.editor.resetDone": "Rol restablecido a la revisión default.",
  "agentRoles.editor.reloaded": "Revisión actual {revision} cargada.",
  "agentRoles.editor.confirmReset":
    "¿Restablecer {role} a la revisión default {revision}? El override explícito permanece en auditoría pero deja de ser efectivo.",
  "agentRoles.editor.confirmResetAction": "Restablecer rol",
  "agentRoles.validation.providerRequired": "Selecciona un proveedor.",
  "agentRoles.validation.modelRequired": "Selecciona un modelo.",
  "agentRoles.validation.modelWhitespace":
    "El modelo no debe contener espacios.",
  "agentRoles.validation.modelTooLong":
    "El modelo debe tener como máximo 128 caracteres.",
  "agentRoles.validation.baseUrl":
    "La URL base debe ser HTTPS, o HTTP en loopback, sin credenciales, query ni fragmento.",
  "agentRoles.validation.range": "{field} debe estar entre {min} y {max}.",
  "agentRoles.validation.capabilityUnknown":
    "No existe capacidad declarada para {provider}/{model}. Core rechazará esta ruta.",
  "agentRoles.validation.inputExceedsContext":
    "Los tokens de entrada superan el contexto declarado de {max}.",
  "agentRoles.validation.outputExceedsModel":
    "Los tokens de salida superan el máximo declarado del modelo de {max}.",
  "agentRoles.validation.contextOverflow":
    "Entrada más salida superan el contexto declarado de {max}.",
  "agentRoles.validation.fallbackRequired":
    "DECLARED_ROUTE requiere un proveedor y un modelo de fallback.",
  "agentRoles.validation.fallbackSame":
    "El fallback debe diferir del proveedor, modelo y thinking primarios.",
  "agentRoles.validation.fallbackCapabilityUnknown":
    "No existe capacidad declarada para el fallback {provider}/{model}.",
  "agentRoles.validation.supervisorTriggerRequired":
    "La supervisión de operación requiere al menos un disparador.",
  "agentRoles.validation.supervisorInterventionsRequired":
    "La supervisión de operación requiere un límite positivo de intervenciones.",
  "agentRoles.validation.supervisorCooldownRequired":
    "Una pausa acotada requiere un cooldown positivo.",
  "agentRoles.validation.supervisorRouteBlocked":
    "La ruta del Operation Manager no es ejecutable. Configúrala y pruébala antes de guardar la política de supervisión.",
  "agentRoles.audit.title": "{title} ({count})",
  "agentRoles.audit.roleTitle": "Auditoría del rol — {role}",
  "agentRoles.audit.runtimeTitle": "Auditoría de la política de runtime",
  "agentRoles.audit.supervisorTitle": "Auditoría de la política del supervisor",
  "agentRoles.audit.loading": "Leyendo auditoría…",
  "agentRoles.audit.error": "No se pudo leer la auditoría: {error}",
  "agentRoles.audit.empty": "No hay entradas de auditoría registradas.",
  "agentRoles.audit.requestFailed": "Falló la petición de auditoría.",
  "agentRoles.audit.action": "Acción",
  "agentRoles.audit.actor": "Actor",
  "agentRoles.audit.detail": "Detalle",
  "agentRoles.audit.subject": "Sujeto",
  "agentRoles.audit.time": "Hora",
  "agentRoles.probe.title": "Capacidad y prueba",
  "agentRoles.probe.description":
    "Los hechos declarados y verificados del modelo provienen de Core. Una prueba realiza como máximo dos llamadas acotadas con la credencial configurada del proveedor; la credencial nunca llega al navegador.",
  "agentRoles.probe.run": "Ejecutar prueba de capacidad",
  "agentRoles.probe.running": "Probando…",
  "agentRoles.probe.noCapability":
    "No existe capacidad declarada para este proveedor y modelo. Configura la capacidad exacta de la ruta antes de probar.",
  "agentRoles.probe.target": "{provider}/{model}",
  "agentRoles.probe.lastProbe": "Última prueba {date}",
  "agentRoles.probe.capabilityTable": "Hechos de capacidad de {role}",
  "agentRoles.probe.capability": "Capacidad",
  "agentRoles.probe.declared": "Declarado",
  "agentRoles.probe.verified": "Verificado",
  "agentRoles.probe.structuredOutput": "Salida estructurada",
  "agentRoles.probe.toolCalls": "Tool calls",
  "agentRoles.probe.contextTokens": "Tokens de contexto",
  "agentRoles.probe.maxOutputTokens": "Máx. tokens de salida",
  "agentRoles.probe.declarationSource": "Fuente de la declaración",
  "agentRoles.probe.verificationSource": "Fuente de verificación",
  "agentRoles.probe.evidenceRef": "Referencia de evidencia",
  "agentRoles.probe.notVerified": "Sin verificar",
  "agentRoles.probe.noEvidence": "Sin evidencia de prueba aplicada",
  "agentRoles.probe.verifiedValueOnly": "No proyectado por separado",
  "agentRoles.probe.status": "Prueba {status}",
  "agentRoles.probe.applied": "Aplicada a la verificación",
  "agentRoles.probe.notApplied": "No aplicada",
  "agentRoles.probe.completed": "Completada {date}",
  "agentRoles.probe.authorization": "Autorización diagnóstica",
  "agentRoles.probe.usage": "Uso medido",
  "agentRoles.probe.maxCalls": "Máx. llamadas",
  "agentRoles.probe.maxInputTokens": "Máx. tokens de entrada",
  "agentRoles.probe.maxCost": "Coste máximo",
  "agentRoles.probe.issued": "Emitida",
  "agentRoles.probe.expires": "Caduca",
  "agentRoles.probe.calls": "Llamadas",
  "agentRoles.probe.inputTokens": "Tokens de entrada",
  "agentRoles.probe.outputTokens": "Tokens de salida",
  "agentRoles.probe.cost": "Coste",
  "agentRoles.probe.usageKnown": "Uso conocido",
  "agentRoles.probe.actor": "Actor",
  "agentRoles.probe.error": "La prueba falló: HTTP {status} ({code}) {message}",
  "agentRoles.probe.redaction":
    "La respuesta es evidencia saneada. Office no renderiza ni almacena ninguna credencial del proveedor.",
  "agentRoles.probe.resultAria": "Resultado de la prueba de capacidad",
  "agentRoles.runtime.title": "Política de runtime",
  "agentRoles.runtime.description":
    "Valores globales de concurrencia, timeout, reintentos, TTL de handoff, no-progress y fallback para cada rol.",
  "agentRoles.policy.sourceNote":
    "Cada campo pertenece a la revisión {revision} ({source}), actualizada {date}.",
  "agentRoles.policy.stale":
    "Otro operador cambió esta revisión de política. Recarga la revisión actual exacta antes de guardar.",
  "agentRoles.runtime.defaultNote":
    "Revisión default {revision}, actualizada {date}.",
  "agentRoles.runtime.maxImplementerConcurrency":
    "Máx. concurrencia de implementadores",
  "agentRoles.runtime.maxImplementerConcurrencyHelp":
    "1–{max}. Aplica a los roles implementer y repairer.",
  "agentRoles.runtime.maxReviewerConcurrency": "Máx. concurrencia de revisores",
  "agentRoles.runtime.maxReviewerConcurrencyHelp":
    "1–{max}. Aplica a cada rol revisor.",
  "agentRoles.runtime.defaultTimeoutSeconds": "Timeout por defecto (segundos)",
  "agentRoles.runtime.defaultTimeoutSecondsHelp":
    "1–{max} segundos. Límite de transporte/liveness, no un tope de productividad.",
  "agentRoles.runtime.defaultMaxRetries": "Reintentos máximos por defecto",
  "agentRoles.runtime.defaultMaxRetriesHelp":
    "0–{max} reintentos tras el primer intento de transporte.",
  "agentRoles.runtime.handoffTtlSeconds": "TTL de handoff (segundos)",
  "agentRoles.runtime.handoffTtlSecondsHelp":
    "1–{max} segundos antes de que caduque un handoff preparado.",
  "agentRoles.runtime.noProgressThresholdPercent":
    "Umbral de observación de no-progress (%)",
  "agentRoles.runtime.noProgressThresholdPercentHelp":
    "Umbral de observación del 1–100% para disparar al supervisor. No puede deshabilitar ni debilitar el breaker determinista de no-progress.",
  "agentRoles.runtime.fallbackMode": "Modo de fallback",
  "agentRoles.runtime.fallbackModeHelp":
    "FAIL_CLOSED prohíbe un fallback declarado; PER_ROLE_DECLARED permite una ruta de fallback exacta y declarada.",
  "agentRoles.runtime.livenessNote":
    "Los timeouts, reintentos y TTL son configuración visible de liveness/transporte. No son topes de productividad y nunca detienen una llamada que progresa.",
  "agentRoles.runtime.defaultValues": "Valores de la política default",
  "agentRoles.runtime.effectiveValues":
    "Efectivo: concurrencia de implementadores {maxImplementerConcurrency}, concurrencia de revisores {maxReviewerConcurrency}, timeout {defaultTimeoutSeconds}s, reintentos {defaultMaxRetries}, TTL de handoff {handoffTtlSeconds}s, no-progress {noProgressThresholdPercent}%, fallback {fallbackMode}.",
  "agentRoles.runtime.confirmReset":
    "¿Restablecer la política de runtime a la revisión default {revision}? La revisión explícita permanece en auditoría pero deja de ser efectiva.",
  "agentRoles.runtime.saved":
    "Revisión de política de runtime {revision} guardada.",
  "agentRoles.runtime.resetDone":
    "Política de runtime restablecida a la revisión default.",
  "agentRoles.supervisor.title": "Política del supervisor",
  "agentRoles.supervisor.description":
    "El Operation Manager de solo lectura observa y propone. Core decide; esta política selecciona disparadores, límites y modo de intervención y está siempre activa.",
  "agentRoles.supervisor.defaultNote":
    "Revisión default {revision}, actualizada {date}.",
  "agentRoles.supervisor.routeAria": "Ruta del rol Operation Manager",
  "agentRoles.supervisor.route": "Ruta del Operation Manager",
  "agentRoles.supervisor.routeDetail":
    "{provider}/{model} · thinking {thinking}",
  "agentRoles.supervisor.triggers": "Disparadores",
  "agentRoles.supervisor.triggersHelp":
    "Disparadores por evento. Los umbrales están acotados 1–{max}.",
  "agentRoles.supervisor.stageTransition": "Transición de etapa",
  "agentRoles.supervisor.reviewerBlocked": "Revisor bloqueado",
  "agentRoles.supervisor.riskChange": "Cambio de riesgo",
  "agentRoles.supervisor.specAmbiguity": "Ambigüedad de especificación",
  "agentRoles.supervisor.ownerMessage": "Mensaje del Owner",
  "agentRoles.supervisor.failedAttempts": "Intentos fallidos",
  "agentRoles.supervisor.failedAttemptsThreshold":
    "Umbral de intentos fallidos",
  "agentRoles.supervisor.repairThreshold": "Umbral de reparaciones",
  "agentRoles.supervisor.repairThresholdValue":
    "Valor del umbral de reparaciones",
  "agentRoles.supervisor.noProgressPercent": "Sin progreso",
  "agentRoles.supervisor.noProgressPercentValue": "Porcentaje de no-progress",
  "agentRoles.supervisor.noProgressDiagnoseAfter":
    "Diagnosticar tras checkpoints estancados",
  "agentRoles.supervisor.noProgressDiagnoseAfterHelp":
    "Piso de runtime requerido, entero 1–{max}. El breaker determinista de no-progreso no es un tope de productividad.",
  "agentRoles.supervisor.budgetWarningPercent":
    "Porcentaje de aviso de presupuesto",
  "agentRoles.supervisor.budgetWarningPercentHelp":
    "0 deshabilita el aviso de telemetría; 1–100 avisa en ese porcentaje. Es un disparador de observación, no un tope.",
  "agentRoles.supervisor.providerFailureThreshold":
    "Fallo repetido del proveedor",
  "agentRoles.supervisor.providerFailureThresholdValue":
    "Umbral de fallos del proveedor",
  "agentRoles.supervisor.thresholdHelp": "Entero 1–{max}.",
  "agentRoles.supervisor.intervention": "Límites de intervención",
  "agentRoles.supervisor.maxInterventions": "Máx. intervenciones por campaña",
  "agentRoles.supervisor.maxInterventionsHelp":
    "La supervisión está siempre activa y requiere un límite positivo (máx {max}).",
  "agentRoles.supervisor.interventionMode": "Modo de intervención",
  "agentRoles.supervisor.interventionModeHelp":
    "PROPOSAL_ONLY deja toda decisión al Owner. La pausa acotada permite que Core aplique solo una pausa acotada; toda otra decisión sigue requiriendo al Owner.",
  "agentRoles.supervisor.proposalOnly": "Solo propuesta (decide el Owner)",
  "agentRoles.supervisor.boundedPause": "Propuesta con pausa acotada de Core",
  "agentRoles.supervisor.cooldown": "Cooldown (segundos)",
  "agentRoles.supervisor.cooldownHelp":
    "0–{max} segundos entre llamadas al supervisor. Una pausa acotada requiere un cooldown positivo.",
  "agentRoles.supervisor.escalate": "Escalar al Owner",
  "agentRoles.supervisor.authorityNote":
    "El Operation Manager es de solo lectura. No puede cambiar autoridad, presupuestos, rutas, leases, aceptación de candidatos ni entrega. ESCALATE y ABORT siempre requieren al Owner.",
  "agentRoles.supervisor.confirmReset":
    "¿Restablecer la política de supervisión de operación a la revisión por defecto {revision}? La revisión explícita permanece en auditoría pero deja de ser efectiva.",
  "agentRoles.supervisor.defaultValues":
    "Valores por defecto de la política de supervisión",
  "agentRoles.supervisor.defaultTriggers":
    "Etapa {stageTransition} · intentos fallidos {failedAttempts} · reparaciones {repair} · sin progreso {noProgress}% · revisor bloqueado {reviewerBlocked}",
  "agentRoles.supervisor.defaultTriggersExtended":
    "Defaults adicionales de disparadores S2b",
  "agentRoles.supervisor.defaultTriggersExtra":
    "Cambio de riesgo {riskChange} · ambigüedad de spec {specAmbiguity} · mensaje del Owner {ownerMessage} · aviso de presupuesto {budgetWarning}% · fallo del proveedor {providerFailure} · diagnosticar tras {diagnoseAfter} checkpoints estancados",
  "agentRoles.supervisor.saved":
    "Política de supervisión de operación revisión {revision} guardada.",
  "agentRoles.supervisor.resetDone":
    "Política de supervisión de operación restablecida a la revisión por defecto.",
  "agentRoles.blockers.title": "Bloqueos de Core",
  "agentRoles.refreshing": "Actualizando la configuración de agentes…",
  "agentRoles.editor.unsaved":
    "Hay cambios sin guardar en el editor del rol seleccionado.",
  "agentRoles.editor.confirmRefresh":
    "Actualizar reemplaza los cambios sin guardar del editor del rol seleccionado. ¿Continuar?",
  "agentRoles.editor.confirmRefreshAction": "Actualizar y descartar cambios",
  "agentRoles.supervisor.editRoute": "Editar ruta del Operation Manager",
  "agentRoles.probe.savedRouteNote":
    "Se prueba la ruta guardada {provider}/{model}; los cambios sin guardar no se prueban.",
  "agentRoles.probe.configureRoute":
    "Configura y guarda un proveedor y un modelo antes de probar.",
  "agentRoles.editor.confirmRoleSwitch":
    "Cambiar a {role} descarta los cambios sin guardar del editor del rol actual. ¿Continuar?",
  "agentRoles.editor.confirmRoleSwitchAction":
    "Cambiar de rol y descartar cambios",
  "agentRoles.editor.confirmReload":
    "Recargar la revisión actual descarta los cambios sin guardar de este editor. ¿Continuar?",
  "agentRoles.editor.confirmReloadAction": "Recargar y descartar cambios",
  "agentRoles.probe.configureRouteShort": "Configura la ruta antes de probar.",
  "agentRoles.probe.noCapabilityShort":
    "No hay capacidad declarada que probar.",

  "agentRuntime.common.cancel": "Cancelar",
  "agentRuntime.value.none": "ninguno",
  "agentRuntime.value.notRecorded": "no registrado",
  "agentRuntime.value.yes": "sí",
  "agentRuntime.value.no": "no",
  "agentRuntime.stage.INTAKE": "Ingesta",
  "agentRuntime.stage.TRIAGE": "Triaje",
  "agentRuntime.stage.PLANNING": "Planificación",
  "agentRuntime.stage.SPECIFICATION": "Especificación",
  "agentRuntime.stage.IMPLEMENTATION": "Implementación",
  "agentRuntime.stage.REVIEW": "Revisión",
  "agentRuntime.stage.SUPERVISION": "Supervisión",
  "agentRuntime.stage.DELIVERY": "Entrega",
  "agentRuntime.stage.TERMINAL": "Terminal",
  "agentRuntime.roleClass.COORDINATION": "Coordinación",
  "agentRuntime.roleClass.ASSESSMENT": "Evaluación",
  "agentRuntime.roleClass.PLANNING": "Planificación",
  "agentRuntime.roleClass.SPECIFICATION": "Especificación",
  "agentRuntime.roleClass.DISCOVERY": "Descubrimiento",
  "agentRuntime.roleClass.IMPLEMENTATION": "Implementación",
  "agentRuntime.roleClass.REPAIR": "Reparación",
  "agentRuntime.roleClass.REVIEW": "Revisión",
  "agentRuntime.roleClass.SUPERVISION": "Supervisión",
  "agentRuntime.title": "Runtime de agentes",
  "agentRuntime.description":
    "Sesiones por rol, hechos congelados, handoffs, hallazgos de supervisión y telemetría por rol de la Campaña, exactamente como los proyecta Core.",
  "agentRuntime.loading": "Cargando la proyección del runtime de agentes…",
  "agentRuntime.fetched": "Obtenido {date}",
  "agentRuntime.refreshing": "Actualizando…",
  "agentRuntime.refresh": "Actualizar",
  "agentRuntime.offline":
    "Office está sin conexión. Se mantiene la última proyección de Core; no se infiere estado.",
  "agentRuntime.stale":
    "La última actualización falló. La proyección mostrada puede estar desactualizada; recarga para recuperarte.",
  "agentRuntime.error.title": "Runtime de agentes no disponible",
  "agentRuntime.error.retry": "Reintentar",
  "agentRuntime.error.unknown": "Fallo inesperado de la API de Core.",
  "agentRuntime.error.typed": "{status} {code}: {message}",

  "agentRuntime.prepare.title": "Preparación",
  "agentRuntime.prepare.openHandoffCount": "{count} handoff(s) abiertos",
  "agentRuntime.prepare.campaignStatus": "Estado de la Campaña",
  "agentRuntime.prepare.stage": "Etapa de Core",
  "agentRuntime.prepare.facts": "Hechos congelados",
  "agentRuntime.prepare.factsFrozenAt": "Congelados {date}",
  "agentRuntime.prepare.factsNotFrozen": "No congelados",
  "agentRuntime.prepare.factsWillFreeze":
    "Core congela los hechos y activa las sesiones por rol cuando la preparación tiene éxito.",
  "agentRuntime.prepare.runtime": "Estado del runtime",
  "agentRuntime.prepare.paused": "En pausa",
  "agentRuntime.prepare.running": "En ejecución",
  "agentRuntime.prepare.hardStop": "Parada dura",
  "agentRuntime.prepare.updatedAt": "actualizado {date}",
  "agentRuntime.prepare.stateMissing": "Sin estado de runtime registrado",
  "agentRuntime.prepare.pauseReason": "Motivo de la pausa: {reason}",
  "agentRuntime.prepare.button": "Preparar el runtime por rol",
  "agentRuntime.prepare.busy": "Preparando…",
  "agentRuntime.prepare.success":
    "Core aceptó la solicitud de preparación. La proyección tipada se actualizó.",
  "agentRuntime.prepare.confirmTitle":
    "¿Preparar esta Campaña mediante su runtime por rol?",
  "agentRuntime.prepare.confirmCampaign": "Campaña: {campaignId}",
  "agentRuntime.prepare.staleTarget":
    "La Campaña cambió mientras esta confirmación estaba abierta. No se preparó nada; revisa la nueva Campaña e inténtalo de nuevo.",
  "agentRuntime.prepare.confirmBody":
    "Core enruta Lead → Triage, después Lead → Planner y después Lead → Spec Manager (una ruta con especificación formal añade el Spec Manager; la supervisión de operación está siempre activa y puede ejecutar su diagnóstico acotado de transición de etapa). Cada paso con modelo usa la ruta congelada de su rol y la autorización existente de esta Campaña; puede haber inferencia facturada.",
  "agentRuntime.prepare.confirmCost":
    "No se muestra un tope fijo de tokens o coste: Core aplica los límites derivados del proveedor y la autorización existente, y registra el uso por rol como telemetría.",
  "agentRuntime.prepare.confirmGates":
    "Core requiere una Campaña AUTHORIZED y una envolvente de inferencia o admisión de suscripción vigente; si falta la admisión, falla cerrado antes de cualquier llamada al modelo.",
  "agentRuntime.prepare.confirmNoAuthority":
    "Esta acción no concede autoridad nueva, no cambia la ruta de ningún rol y no aprueba ningún candidato.",
  "agentRuntime.prepare.confirmAction": "Confirmar y preparar",
  "agentRuntime.prepare.disabled.status":
    "La preparación requiere una Campaña AUTHORIZED. Estado actual: {status}.",
  "agentRuntime.prepare.disabled.stopped":
    "La preparación está deshabilitada mientras el runtime está en pausa o detenido ({reason}).",
  "agentRuntime.prepare.disabled.stage":
    "La preparación ya alcanzó la etapa {stage}. Inspecciona el ledger de handoffs en vez de volver a despachar llamadas al modelo.",
  "agentRuntime.prepare.disabled.handoffs":
    "Ya existen handoffs para esta Campaña. Inspecciona el ledger en vez de preparar de nuevo.",

  "agentRuntime.facts.title": "Hechos congelados",
  "agentRuntime.facts.readOnly":
    "Hechos congelados por Core; Office no puede editarlos.",
  "agentRuntime.facts.emptyTitle": "Sin hechos congelados",
  "agentRuntime.facts.emptyDescription":
    "Core no ha congelado hechos de rol para esta Campaña. No se infiere ninguna ruta, ruta de archivos ni revisión.",
  "agentRuntime.facts.campaign": "Campaña",
  "agentRuntime.facts.project": "Proyecto",
  "agentRuntime.facts.operation": "Operación",
  "agentRuntime.facts.risk": "Riesgo",
  "agentRuntime.facts.assurance": "Aseguramiento",
  "agentRuntime.facts.maxOutputBytes": "Bytes máximos de salida",
  "agentRuntime.facts.runtimePolicyRevision": "Revisión de política de runtime",
  "agentRuntime.facts.supervisorPolicyRevision":
    "Revisión de política del supervisor",
  "agentRuntime.facts.createdBy": "Congelado por",
  "agentRuntime.facts.createdAt": "Congelado el",
  "agentRuntime.facts.preparedAt": "Preparado el",
  "agentRuntime.facts.allowedPaths": "Rutas permitidas",
  "agentRuntime.facts.forbiddenPaths": "Rutas prohibidas",
  "agentRuntime.facts.toolPackRevisions": "Revisiones de tool packs",
  "agentRuntime.facts.routeRevisions": "Revisiones de rutas",
  "agentRuntime.facts.definitionRevisions": "Revisiones de definición",

  "agentRuntime.planPaths.title": "Rutas planificadas de las unidades",
  "agentRuntime.planPaths.description":
    "Rutas de solo lectura del work graph congelado del Planner. El boundary del repositorio del Proyecto es sólo el límite exterior; estas rutas de unidad son el alcance exacto planificado y no pueden editarse aquí.",
  "agentRuntime.planPaths.loading": "Cargando las rutas del plan congelado…",
  "agentRuntime.planPaths.emptyNoRequest":
    "Aún no hay una solicitud de work graph del Planner vinculada a esta Campaña.",
  "agentRuntime.planPaths.emptyNoGraph":
    "Core aún no tiene un work graph congelado del Planner para esta solicitud.",
  "agentRuntime.planPaths.error":
    "No se pudieron cargar las rutas del plan congelado: {error}",
  "agentRuntime.planPaths.invalid":
    "Core devolvió una proyección del plan que Office no pudo interpretar; no se muestran rutas del plan.",
  "agentRuntime.planPaths.unit": "Unidad",
  "agentRuntime.planPaths.titleColumn": "Título",
  "agentRuntime.planPaths.paths": "Rutas planificadas",
  "agentRuntime.planPaths.readOnly": "Solo lectura",
  "agentRuntime.planPaths.noPaths": "No hay rutas registradas para esta unidad",
  "agentRuntime.planPaths.graphDigest": "Digest del plan {digest}",

  "agentRuntime.sessions.title": "Sesiones por rol",
  "agentRuntime.sessions.hint":
    "{count} sesión(es) registradas por Core. La autoridad y los tool packs de rol son propiedad del código.",
  "agentRuntime.sessions.emptyTitle": "Sin sesiones por rol",
  "agentRuntime.sessions.emptyDescription":
    "Core no ha activado ninguna sesión de rol para esta Campaña.",
  "agentRuntime.sessions.caption": "Sesiones por rol de la Campaña",
  "agentRuntime.sessions.role": "Rol",
  "agentRuntime.sessions.session": "Sesión",
  "agentRuntime.sessions.state": "Estado",
  "agentRuntime.sessions.identity": "Identidad y principal",
  "agentRuntime.sessions.identityValue": "identidad {identity}",
  "agentRuntime.sessions.principalValue": "principal {principal}",
  "agentRuntime.sessions.route": "Ruta",
  "agentRuntime.sessions.routeRevision": "revisión de ruta {revision}",
  "agentRuntime.sessions.revisions": "Revisiones",
  "agentRuntime.sessions.definitionRevision":
    "revisión de definición {revision}",
  "agentRuntime.sessions.toolPack": "Tool pack",
  "agentRuntime.sessions.toolPackReadOnly":
    "Propiedad del código; solo lectura en Office.",
  "agentRuntime.sessions.definition": "Definición de solo lectura",
  "agentRuntime.sessions.definitionFacts":
    "solo lectura {readOnly} · escribe artefactos {writes} · salida estructurada {structured} · tool calls {tools}",
  "agentRuntime.sessions.authorityReadOnly":
    "La autoridad y el tool pack provienen de la definición de rol propiedad del código; Office no tiene control de edición.",
  "agentRuntime.sessions.definitionMissing":
    "No se devolvió la definición del rol; se muestran los valores congelados de la sesión sin inferencia.",
  "agentRuntime.sessions.definitionError":
    "No se pudieron actualizar las definiciones de rol: {error}. Los valores de sesión siguen visibles.",

  "agentRuntime.leases.title": "Leases de escritura",
  "agentRuntime.leases.hint":
    "La identidad del lease, su generación, rutas y caducidad son hechos de fencing propiedad de Core.",
  "agentRuntime.leases.emptyTitle": "Sin leases de escritura",
  "agentRuntime.leases.emptyDescription":
    "No se ha emitido ningún lease de escritor para esta Campaña en el slice actual del runtime.",
  "agentRuntime.leases.caption": "Leases de escritura de la Campaña",
  "agentRuntime.leases.workUnit": "Unidad de trabajo",
  "agentRuntime.leases.role": "Rol",
  "agentRuntime.leases.session": "Sesión",
  "agentRuntime.leases.paths": "Rutas",
  "agentRuntime.leases.generation": "Generación",
  "agentRuntime.leases.state": "Estado",
  "agentRuntime.leases.expires": "Caduca",

  "agentRuntime.policy.title": "Límites de scheduler y handoffs",
  "agentRuntime.policy.hint":
    "Valores efectivos de la revisión con su fuente exacta. Son límites de recursos, liveness y backpressure, no topes de productividad.",
  "agentRuntime.policy.revision": "Revisión {revision} · {source}",
  "agentRuntime.policy.maxOpenHandoffs": "Máximo de handoffs abiertos",
  "agentRuntime.policy.maxHandoffDepth": "Profundidad máxima de handoff",
  "agentRuntime.policy.maxHandoffBytes": "Bytes máximos de handoff",
  "agentRuntime.policy.handoffTtlSeconds": "TTL de handoff (segundos)",
  "agentRuntime.policy.leaseTtlSeconds": "TTL de lease (segundos)",
  "agentRuntime.policy.leaseRenewalGraceSeconds":
    "Gracia de renovación de lease (segundos)",
  "agentRuntime.policy.sessionIdleTimeoutSeconds":
    "Timeout de sesión inactiva (segundos)",
  "agentRuntime.policy.streamingModelGuardSeconds":
    "Guarda de modelo en streaming (segundos)",
  "agentRuntime.policy.streamingGuardHelp":
    "Se aplica solo a rutas verificadas en streaming y se reinicia con el progreso del proveedor; no es un plazo máximo de llamada.",
  "agentRuntime.policy.nonStreamingModelGuard": "Guarda sin streaming",
  "agentRuntime.policy.nonStreamingGuardHelp":
    "La liveness del transporte nunca se convierte en un fallo por tiempo transcurrido.",
  "agentRuntime.policy.cancelGraceSeconds": "Gracia de cancelación (segundos)",
  "agentRuntime.policy.actor": "Actor de la política",
  "agentRuntime.policy.reason": "Motivo de la política",
  "agentRuntime.policy.createdAt": "Política creada",
  "agentRuntime.policy.sourceManifest": "Manifiesto de fuentes por campo",
  "agentRuntime.policy.notCap":
    "Ningún valor de este panel es una cuota de productividad. El breaker determinista de no-progreso sigue siendo la única parada automática.",

  "agentRuntime.handoffs.title": "Ledger de handoffs",
  "agentRuntime.handoffs.hint":
    "{count} envelope(s) validados de factory.handoff.v1. Solo Core los transiciona.",
  "agentRuntime.handoffs.replayNote":
    "Replay devuelve el recibo durable anterior. No admite un handoff nuevo, no cambia el estado y no llama a un modelo.",
  "agentRuntime.handoffs.truncated":
    "Esta proyección para el navegador está truncada. El envelope durable de Core permanece completo.",
  "agentRuntime.handoffs.emptyTitle": "Sin handoffs",
  "agentRuntime.handoffs.emptyDescription":
    "No hay ningún handoff entre roles registrado para esta Campaña.",
  "agentRuntime.handoffs.caption": "Ledger de handoffs de la Campaña",
  "agentRuntime.handoffs.route": "Ruta",
  "agentRuntime.handoffs.task": "Tarea y esquema",
  "agentRuntime.handoffs.state": "Estado",
  "agentRuntime.handoffs.constraints": "Restricciones",
  "agentRuntime.handoffs.lease": "Lease",
  "agentRuntime.handoffs.timing": "Tiempos",
  "agentRuntime.handoffs.actions": "Acciones",
  "agentRuntime.handoffs.terminal": "Terminal",
  "agentRuntime.handoffs.open": "Abierto",
  "agentRuntime.handoffs.revisions": "spec {spec} · grafo {graph}",
  "agentRuntime.handoffs.leaseGeneration": "generación {generation}",
  "agentRuntime.handoffs.created": "creado {date}",
  "agentRuntime.handoffs.updated": "actualizado {date}",
  "agentRuntime.handoffs.expires": "caduca {date}",
  "agentRuntime.handoffs.inspect": "Inspeccionar",
  "agentRuntime.handoffs.hide": "Ocultar",
  "agentRuntime.handoffs.replay": "Replay",
  "agentRuntime.handoffs.replaying": "Reproduciendo…",
  "agentRuntime.handoffs.cancel": "Cancelar handoff",
  "agentRuntime.handoffs.cancelling": "Cancelando…",
  "agentRuntime.handoffs.noCancel": "Sin cancelación desde {state}",
  "agentRuntime.handoffs.detailLoading": "Cargando el detalle del handoff…",
  "agentRuntime.handoffs.detailTitle": "Handoff {id}",
  "agentRuntime.handoffs.id": "Id del handoff",
  "agentRuntime.handoffs.correlation": "Id de correlación",
  "agentRuntime.handoffs.idempotency": "Clave de idempotencia",
  "agentRuntime.handoffs.parent": "Handoff padre",
  "agentRuntime.handoffs.fromSession": "Sesión origen",
  "agentRuntime.handoffs.toSession": "Sesión destino",
  "agentRuntime.handoffs.expectedSchema": "Esquema esperado",
  "agentRuntime.handoffs.inputs": "JSON de entradas",
  "agentRuntime.handoffs.evidenceRefs": "JSON de referencias de evidencia",
  "agentRuntime.handoffs.contextManifest": "JSON del manifiesto de contexto",
  "agentRuntime.handoffs.receipts": "Recibos",
  "agentRuntime.handoffs.noReceipts": "No hay ningún recibo registrado.",
  "agentRuntime.handoffs.receiptsCaption": "Recibos del handoff",
  "agentRuntime.handoffs.receiptSequence": "Secuencia",
  "agentRuntime.handoffs.receiptState": "Estado",
  "agentRuntime.handoffs.receiptReplayed": "Reproducido",
  "agentRuntime.handoffs.receiptActor": "Actor de Core",
  "agentRuntime.handoffs.receiptDetail": "Detalle",
  "agentRuntime.handoffs.receiptCreated": "Creado",
  "agentRuntime.handoffs.replayed":
    "Core devolvió el recibo anterior; no cambió el estado y no se llamó a ningún modelo.",
  "agentRuntime.handoffs.cancelled":
    "Core registró el recibo de cancelación del handoff.",
  "agentRuntime.handoffs.confirmCancelTitle": "¿Cancelar este handoff?",
  "agentRuntime.handoffs.confirmCancelBody":
    "Core transicionará el handoff {id} a CANCELLED y añadirá un recibo. Un handoff terminal rechaza esta acción.",
  "agentRuntime.handoffs.cancelReason": "Motivo de cancelación",
  "agentRuntime.handoffs.cancelReasonHelp":
    "Requerido por esta superficie y registrado por Core. No termina una sesión de proveedor.",
  "agentRuntime.handoffs.confirmCancel": "Confirmar cancelación",

  "agentRuntime.supervision.title": "Supervisión de la operación",
  "agentRuntime.supervision.hint":
    "El Operation Manager es de solo lectura: diagnostica y propone; Core decide y aplica.",
  "agentRuntime.supervision.emptyTitle": "Sin registros de supervisión",
  "agentRuntime.supervision.emptyDescription":
    "No hay ningún hallazgo, propuesta o decisión registrados para esta Campaña.",
  "agentRuntime.supervision.findings": "Hallazgos ({count})",
  "agentRuntime.supervision.noFindings": "No hay ningún hallazgo registrado.",
  "agentRuntime.supervision.findingsCaption": "Hallazgos de supervisión",
  "agentRuntime.supervision.finding": "Hallazgo",
  "agentRuntime.supervision.trigger": "Disparador y categoría",
  "agentRuntime.supervision.severity": "Severidad",
  "agentRuntime.supervision.summary": "Resumen",
  "agentRuntime.supervision.confidence": "Confianza",
  "agentRuntime.supervision.policyRevision": "Revisión de política",
  "agentRuntime.supervision.createdAt": "Creado",
  "agentRuntime.supervision.supervisorSession": "sesión {session}",
  "agentRuntime.supervision.proposals": "Propuestas ({count})",
  "agentRuntime.supervision.noProposals":
    "No hay ninguna propuesta registrada.",
  "agentRuntime.supervision.proposalsCaption": "Propuestas de intervención",
  "agentRuntime.supervision.proposal": "Propuesta",
  "agentRuntime.supervision.decision": "Decisión",
  "agentRuntime.supervision.targetRole": "Rol objetivo",
  "agentRuntime.supervision.reason": "Motivo",
  "agentRuntime.supervision.risk": "Riesgo",
  "agentRuntime.supervision.owner": "Requisito del Owner",
  "agentRuntime.supervision.state": "Estado",
  "agentRuntime.supervision.expiresAt": "Caduca",
  "agentRuntime.supervision.actions": "Acciones",
  "agentRuntime.supervision.ownerRequired": "Owner requerido",
  "agentRuntime.supervision.corePermitted": "La política permite a Core",
  "agentRuntime.supervision.noAction": "Sin control de decisión en {state}",
  "agentRuntime.supervision.decisions": "Decisiones ({count})",
  "agentRuntime.supervision.noDecisions": "No hay ninguna decisión registrada.",
  "agentRuntime.supervision.decisionsCaption": "Decisiones de supervisión",
  "agentRuntime.supervision.disposition": "Disposición",
  "agentRuntime.supervision.appliedTransition": "Transición aplicada",
  "agentRuntime.supervision.actor": "Actor",
  "agentRuntime.supervision.findingRef": "hallazgo {id}",
  "agentRuntime.supervision.decide": "Registrar decisión del Owner",
  "agentRuntime.supervision.confirmTitle":
    "¿Registrar esta decisión del Owner?",
  "agentRuntime.supervision.confirmBody":
    "La propuesta {proposal} solicita {decision} y está en estado {state}. Core aplica la disposición exacta de la propuesta bajo la política actual del supervisor y registra una decisión auditable.",
  "agentRuntime.supervision.ownerOnly":
    "Solo el Owner autenticado puede registrar esta decisión. Core rechaza a los principales de rol y del Lead.",
  "agentRuntime.supervision.confirmEffect":
    "Core rechaza o caduca una propuesta obsoleta, caducada o ya decidida; aquí no se infiere estado.",
  "agentRuntime.supervision.decisionReason": "Motivo de la decisión",
  "agentRuntime.supervision.reasonHelp":
    "Requerido por esta superficie y almacenado con la decisión de Core.",
  "agentRuntime.supervision.reasonRequired":
    "Introduce un motivo antes de registrar la decisión.",
  "agentRuntime.supervision.deciding": "Registrando…",
  "agentRuntime.supervision.confirmAction": "Confirmar decisión del Owner",
  "agentRuntime.supervision.success":
    "Core registró la decisión del Owner. La proyección de supervisión se actualizó.",

  "agentRuntime.usage.title": "Uso por rol",
  "agentRuntime.usage.hint":
    "Los tokens, el coste y la latencia son telemetría, nunca un tope de productividad ni autoridad.",
  "agentRuntime.usage.knownOnly":
    "Los totales medidos excluyen las llamadas no medidas; no se estima ningún valor.",
  "agentRuntime.usage.emptyTitle": "Sin uso por rol",
  "agentRuntime.usage.emptyDescription":
    "Core no ha registrado ninguna llamada al modelo por rol para esta Campaña.",
  "agentRuntime.usage.roleSummary": "Uso del rol {role}",
  "agentRuntime.usage.measured": "Medido",
  "agentRuntime.usage.unmeasured": "NO MEDIDO",
  "agentRuntime.usage.partial": "{measured}/{total} medidos",
  "agentRuntime.usage.calls": "Llamadas",
  "agentRuntime.usage.inputTokens": "Tokens de entrada",
  "agentRuntime.usage.outputTokens": "Tokens de salida",
  "agentRuntime.usage.cost": "Coste (µ)",
  "agentRuntime.usage.latency": "Latencia",
  "agentRuntime.usage.latencyValue": "{value} ms",
  "agentRuntime.usage.outcomes": "Resultados",
  "agentRuntime.usage.caption": "Registros de uso por rol",
  "agentRuntime.usage.role": "Rol",
  "agentRuntime.usage.route": "Ruta",
  "agentRuntime.usage.purpose": "Propósito",
  "agentRuntime.usage.tokens": "Tokens",
  "agentRuntime.usage.tokenValue": "{input} entrada / {output} salida",
  "agentRuntime.usage.outcome": "Resultado",
  "agentRuntime.usage.session": "Sesión / handoff",
  "agentRuntime.usage.createdAt": "Creado",
  "agentRuntime.usage.routeRevision": "revisión de ruta {revision}",
  "agentRuntime.usage.handoff": "handoff {id}",
  "agentRuntime.usage.notCap":
    "Esta vista no limita ni clasifica la productividad. El breaker determinista de no-progreso sigue siendo la única parada automática.",
  "nav.toolGrants": "Permisos de herramientas",
  "toolGrants.title": "Permisos y adquisición de herramientas",
  "toolGrants.description":
    "Inspecciona y gobierna qué fuentes de herramientas confía la Factory, qué clases de capacidad puede conceder automáticamente Core y los permisos temporales exactos emitidos para un intento de Campaña. Core sigue siendo el único emisor.",
  "toolGrants.refresh": "Actualizar",
  "toolGrants.refreshConfirm":
    "Tienes cambios sin guardar en la política. Actualizar los descarta y recarga la proyección de Core.",
  "toolGrants.refreshConfirmAction": "Descartar y actualizar",
  "toolGrants.offline":
    "Estás sin conexión. La última política, el catálogo y los permisos cargados siguen visibles; una mutación puede fallar y mostrará su error tipado de Core.",
  "toolGrants.meta.fetched": "Cargado {date}",
  "toolGrants.meta.sources": "{count} fuentes",
  "toolGrants.meta.grants": "{count} permisos",
  "toolGrants.value.none": "ninguno",
  "toolGrants.value.yes": "Sí",
  "toolGrants.value.no": "No",
  "toolGrants.error.unauthorized":
    "Core rechazó la solicitud (401). Vuelve a iniciar sesión con una sesión de dispositivo autenticada.",
  "toolGrants.error.forbidden":
    "Core rechazó la solicitud (403). Falló la comprobación CSRF u origen del navegador, o esta sesión de dispositivo no está autorizada para modificar permisos de herramientas.",
  "toolGrants.error.forbiddenCode":
    "Core rechazó la solicitud (403) con el código {code}. Puede ser un fallo de CSRF/origen o una denegación de la política de Core; actualiza y revisa la política efectiva antes de reintentar.",
  "toolGrants.error.notFound":
    "Core no encontró esta política, fuente, permiso, solicitud o Campaña (404).",
  "toolGrants.error.conflict":
    "Core rechazó el cambio porque entra en conflicto con el estado durable actual: {message}",
  "toolGrants.error.policyRevisionChanged":
    "La revisión de la política de adquisición cambió después de crear esta solicitud. Core falla la decisión de forma cerrada; actualiza y revisa la política actual antes de decidir de nuevo.",
  "toolGrants.error.ownerRequestDecided":
    "Esta solicitud del Owner ya fue decidida o expiró. Actualiza para ver la decisión durable.",
  "toolGrants.error.grantRevoked":
    "Este permiso ya no está ACTIVE. Core solo revoca permisos ACTIVE; actualiza para ver su estado terminal.",
  "toolGrants.error.policyDisabled":
    "La adquisición de herramientas está deshabilitada en la política efectiva. Core falla el despacho V3 de forma cerrada hasta que el Owner la habilite.",
  "toolGrants.error.ownerSessionRequired":
    "Core requiere una sesión de dispositivo del Owner autenticada para esta acción. El bearer compartido del operador no es una identidad del Owner.",
  "toolGrants.error.typed":
    "La solicitud a Core falló ({status}, {code}): {message}",
  "toolGrants.error.unknown": "La solicitud falló sin un error tipado de Core.",
  "toolGrants.source.owner": "Cambiado por el Owner",
  "toolGrants.source.seededDefault": "Valor sembrado por defecto",
  "toolGrants.scope.deployment": "Despliegue",
  "toolGrants.scope.none": "ninguno registrado",
  "toolGrants.scope.paths": "rutas",
  "toolGrants.scope.argv": "argv",
  "toolGrants.scope.urls": "URL",
  "toolGrants.scope.lease": "lease",
  "toolGrants.scope.network": "red permitida",
  "toolGrants.class.READ_REPOSITORY": "Lectura de repositorio",
  "toolGrants.class.WRITE_SCOPED": "Escritura acotada",
  "toolGrants.class.EXECUTE_FROZEN": "Ejecución congelada",
  "toolGrants.class.EXECUTE_ARBITRARY": "Ejecución arbitraria",
  "toolGrants.class.MCP_READONLY": "MCP de solo lectura",
  "toolGrants.class.NETWORK": "Red",
  "toolGrants.class.SECRETS": "Secretos",
  "toolGrants.class.NEW_MCP_SERVER": "Nuevo servidor MCP",
  "toolGrants.class.EXTERNAL_SIDE_EFFECT": "Efecto secundario externo",
  "toolGrants.classHelp.READ_REPOSITORY":
    "Leer archivos y metadatos del repositorio dentro del alcance congelado.",
  "toolGrants.classHelp.WRITE_SCOPED":
    "Escribir solo las rutas exactas de la unidad del WorkGraph congelado dentro del límite del proyecto.",
  "toolGrants.classHelp.EXECUTE_FROZEN":
    "Ejecutar el argv exacto de la comprobación congelada.",
  "toolGrants.classHelp.EXECUTE_ARBITRARY":
    "Ejecutar argv arbitrario solo dentro del lease/WorkUnit activo, sin red ni secretos.",
  "toolGrants.classHelp.MCP_READONLY":
    "Leer mediante la pasarela MCP mediada por Core y el alcance del repositorio.",
  "toolGrants.classHelp.NETWORK":
    "Alcanzar un destino de red externo. Requiere decisión del Owner por defecto.",
  "toolGrants.classHelp.SECRETS":
    "Leer una credencial o secreto. Requiere decisión del Owner por defecto.",
  "toolGrants.classHelp.NEW_MCP_SERVER":
    "Usar una herramienta cuyo servidor MCP ya debe estar registrado y ser confiable; la confianza es distinta del permiso.",
  "toolGrants.classHelp.EXTERNAL_SIDE_EFFECT":
    "Llamar a una herramienta con capacidad de escritura. El permiso autoriza solo la llamada; entrega, PR y merge conservan su propia autorización.",
  "toolGrants.missing.AUTO_GRANT_THEN_REPLAN":
    "Conceder automáticamente y luego replanificar",
  "toolGrants.missing.REPLAN_THEN_ESCALATE": "Replanificar y luego escalar",
  "toolGrants.missing.BLOCK": "Bloquear de inmediato",
  "toolGrants.policy.title": "Política de adquisición de herramientas",
  "toolGrants.policy.description":
    "La política de despliegue efectiva que Core usa antes de emitir un permiso ligado a un intento. Cada campo muestra su fuente y la revisión exacta.",
  "toolGrants.policy.seededDefault": "Valores sembrados",
  "toolGrants.policy.ownerOverride": "Anulación del Owner",
  "toolGrants.policy.revision": "revisión {revision}",
  "toolGrants.policy.meta":
    "Alcance {scope} · revisión {revision} · guardada {date}",
  "toolGrants.policy.createdBy": "Guardada por {actor}: {reason}",
  "toolGrants.policy.defaultMeta":
    "Revisión sembrada por defecto {revision} guardada {date}",
  "toolGrants.policy.stale":
    "Esta política cambió en Core después de cargarla. Actualiza antes de guardar para no sobrescribir una revisión más nueva.",
  "toolGrants.policy.reload": "Recargar política",
  "toolGrants.policy.loading": "Cargando la política de adquisición…",
  "toolGrants.policy.loadErrorTitle":
    "Core no devolvió la política de adquisición",
  "toolGrants.policy.staleLoad":
    "La última actualización de la política falló; la revisión anterior sigue visible. {error}",
  "toolGrants.policy.disabledNote":
    "La adquisición está deshabilitada. Core falla el despacho V3 de forma cerrada con AGENT_TOOL_POLICY_DISABLED hasta que un Owner la vuelva a habilitar.",
  "toolGrants.policy.enabled": "Adquisición habilitada",
  "toolGrants.policy.enabledHelp":
    "Cuando está deshabilitada, no se emite ningún permiso de herramienta para un intento V3.",
  "toolGrants.policy.classesTitle": "Disposición de clases de capacidad",
  "toolGrants.policy.classesHelp":
    "Cada clase de capacidad debe ser automática o aprobada por el Owner. Los conjuntos son disjuntos y exhaustivos; no hay disposición implícita.",
  "toolGrants.policy.classSource": "Fuente del conjunto de clases",
  "toolGrants.policy.ownerOnlyDefault": "Solo Owner por defecto",
  "toolGrants.policy.ownerOnlyRequired": "Solo Owner (obligatorio)",
  "toolGrants.policy.ownerOnlyLocked":
    "{class} debe seguir siendo concedida por el Owner. Automático eliminaría la aprobación del Owner; Core rechaza esa política.",
  "toolGrants.policy.ownerOnlyInvalid":
    "Core devolvió una disposición automática inválida para {class}. Restaura la disposición Owner antes de guardar.",
  "toolGrants.policy.restoreOwner": "Restaurar disposición Owner",
  "toolGrants.policy.dispositionFor": "Disposición para {class}",
  "toolGrants.policy.dispositionAuto": "Automática (Core emite)",
  "toolGrants.policy.dispositionOwner": "Requiere aprobación del Owner",
  "toolGrants.policy.sourcesTitle": "Fuentes confiables",
  "toolGrants.policy.sourcesHelp":
    "La segunda puerta de confianza. Una fuente debe ser confiable en el catálogo y estar nombrada aquí; quitarla de esta lista detiene nuevas concesiones automáticas sin retirar la confianza del catálogo.",
  "toolGrants.policy.sourcesSource": "Fuente de fuentes confiables",
  "toolGrants.policy.sourcesUnavailable":
    "No se pudo cargar el catálogo confiable, así que no hay nuevas fuentes disponibles. Las fuentes actuales de la política siguen visibles. {error}",
  "toolGrants.policy.trustFirst":
    "Confía primero en esta fuente desde el catálogo.",
  "toolGrants.policy.sourceNotInCatalog": "No está en el catálogo",
  "toolGrants.policy.sourceNotInCatalogHelp":
    "Este id de fuente está en la política pero no en el catálogo cargado. Core rechaza guardar una fuente no confiable; quítala salvo que el catálogo se actualice.",
  "toolGrants.policy.noSourcesWarning":
    "La política no confía en ninguna fuente. Ninguna herramienta puede concederse automáticamente, incluso si su fuente es confiable.",
  "toolGrants.policy.sourceGateNote":
    "La confianza del catálogo es unidireccional. Quitar una fuente aquí revoca su uso efectivo; no desconfía de la entrada del catálogo.",
  "toolGrants.policy.maxGrantsPerAttempt": "Máximo de permisos por intento",
  "toolGrants.policy.maxGrantsPerAttemptHelp":
    "Tope duro entre 1 y {max} para un intento.",
  "toolGrants.policy.grantTtlSecs": "TTL predeterminado del permiso (segundos)",
  "toolGrants.policy.grantTtlSecsHelp":
    "Vida útil de un permiso nuevo. Comienza cuando Core emite el permiso.",
  "toolGrants.policy.maxTtlSecs": "TTL máximo del permiso (segundos)",
  "toolGrants.policy.maxTtlSecsHelp":
    "Techo duro de hasta {max}; debe ser al menos el TTL predeterminado.",
  "toolGrants.policy.maxReplansBeforeEscalation":
    "Replanificaciones antes de escalar",
  "toolGrants.policy.maxReplansBeforeEscalationHelp":
    "Replanificaciones acotadas entre 0 y {max} antes de que Core registre ESCALATED.",
  "toolGrants.policy.onMissingTool": "Herramienta faltante",
  "toolGrants.policy.onMissingToolHelp":
    "Comportamiento determinista de Core cuando el plan congelado necesita una herramienta que no está en el paquete ni en el catálogo.",
  "toolGrants.policy.changeReason": "Motivo del cambio",
  "toolGrants.policy.changeReasonHelp":
    "Obligatorio. Se guarda literalmente en la auditoría append-only de la política.",
  "toolGrants.policy.reasonRequired":
    "Introduce un motivo antes de guardar o restablecer.",
  "toolGrants.policy.saving": "Guardando…",
  "toolGrants.policy.save": "Guardar revisión",
  "toolGrants.policy.saved":
    "Core guardó la revisión {revision} de la política.",
  "toolGrants.policy.reset": "Restablecer al valor sembrado",
  "toolGrants.policy.resetHelp":
    "Crea una revisión nueva desde el valor sembrado {revision}; no borra el historial.",
  "toolGrants.policy.resetDone":
    "Core restableció la política en la revisión {revision}.",
  "toolGrants.policy.confirmDisable":
    "¿Deshabilitar la adquisición de herramientas? Core fallará el despacho V3 de forma cerrada hasta que un Owner la habilite de nuevo. El cambio queda auditado.",
  "toolGrants.policy.confirmDisableAction": "Deshabilitar adquisición",
  "toolGrants.policy.confirmReset":
    "¿Restablecer la política a la revisión sembrada {revision}?",
  "toolGrants.policy.confirmResetReason":
    "El motivo del cambio anterior se escribe en la auditoría. Esto crea una revisión nueva y nunca borra la actual.",
  "toolGrants.policy.confirmResetAction": "Restablecer política",
  "toolGrants.policy.defaultValues": "Valores sembrados por defecto",
  "toolGrants.policy.defaultClasses": "Automáticas: {auto}. Owner: {owner}.",
  "toolGrants.policy.defaultNote":
    "La revisión por defecto se conserva aunque haya una anulación del Owner activa. Restablecer escribe una revisión nueva con estos valores.",
  "toolGrants.policy.validation.tooManySources":
    "Se permiten como máximo 32 fuentes confiables.",
  "toolGrants.policy.validation.sourceIdentity":
    "Cada fuente confiable necesita un id de fuente no vacío.",
  "toolGrants.policy.validation.classesExhaustive":
    "Cada clase de capacidad necesita una disposición explícita.",
  "toolGrants.policy.validation.ownerOnlyRequired":
    "NETWORK, SECRETS y EXECUTE_ARBITRARY deben seguir siendo concedidas por el Owner.",
  "toolGrants.policy.validation.range":
    "{field} debe ser un entero entre {min} y {max}.",
  "toolGrants.policy.validation.ttlOrder":
    "El TTL máximo debe ser al menos el TTL predeterminado ({grantTtl} segundos).",
  "toolGrants.policy.auditTitle": "Auditoría de la política",
  "toolGrants.policy.auditTitleCount": "Auditoría de la política ({count})",
  "toolGrants.policy.auditLoading": "Cargando la auditoría de la política…",
  "toolGrants.policy.auditError":
    "No se pudo cargar la auditoría de la política: {error}",
  "toolGrants.policy.auditEmpty":
    "No hay entradas de auditoría de la política.",
  "toolGrants.policy.auditAction": "Acción",
  "toolGrants.policy.auditRevision": "Revisión",
  "toolGrants.policy.auditActor": "Actor",
  "toolGrants.policy.auditReason": "Motivo",
  "toolGrants.policy.auditTime": "Registrado",
  "toolGrants.catalog.title": "Catálogo confiable",
  "toolGrants.catalog.description":
    "Fuentes Core, adaptador y MCP registradas. El registro siempre crea una fuente no confiable; la confianza es una decisión explícita y auditada del Owner.",
  "toolGrants.catalog.trustOneWay":
    "La confianza de Core es unidireccional: una fuente confiable existente no puede dejar de serlo en el mismo registro. Para dejar de usarla, quítala de las fuentes confiables de la política; la entrada del catálogo permanece como procedencia durable.",
  "toolGrants.catalog.refresh": "Actualizar catálogo",
  "toolGrants.catalog.loading": "Cargando fuentes del catálogo…",
  "toolGrants.catalog.empty": "No hay fuentes registradas en el catálogo.",
  "toolGrants.catalog.source": "Fuente",
  "toolGrants.catalog.kind": "Tipo",
  "toolGrants.catalog.uri": "URI",
  "toolGrants.catalog.catalogTrust": "Confianza del catálogo",
  "toolGrants.catalog.policyTrust": "Confianza de la política",
  "toolGrants.catalog.registered": "Registrada",
  "toolGrants.catalog.actions": "Acciones",
  "toolGrants.catalog.trusted": "Confiable",
  "toolGrants.catalog.untrusted": "No confiable",
  "toolGrants.catalog.inPolicy": "En la política",
  "toolGrants.catalog.notInPolicy": "Fuera de la política",
  "toolGrants.catalog.trustAction": "Confiar en la fuente",
  "toolGrants.catalog.addToPolicyAction": "Añadir a la política",
  "toolGrants.catalog.removeFromPolicyAction": "Quitar de la política",
  "toolGrants.catalog.trustedNotice": "Core confió en {source}.",
  "toolGrants.catalog.registeredNotice":
    "Core registró {source} como no confiable.",
  "toolGrants.catalog.addedToPolicyNotice":
    "Core añadió {source} a las fuentes confiables de la política.",
  "toolGrants.catalog.removedFromPolicyNotice":
    "Core quitó {source} de las fuentes confiables de la política. La confianza del catálogo no cambió.",
  "toolGrants.catalog.savePolicyFirst":
    "Guarda o descarta los cambios de la política antes de cambiar aquí la confianza de sus fuentes.",
  "toolGrants.catalog.invalidPolicy":
    "La proyección de la política efectiva es inválida, así que Office no escribirá una revisión de confianza de fuentes. Repara la política primero.",
  "toolGrants.catalog.policyStale":
    "La política cambió en Core. Recarga la política antes de cambiar sus fuentes confiables.",
  "toolGrants.catalog.confirmTrustTitle": "¿Confiar en {source}?",
  "toolGrants.catalog.confirmTrustEffect":
    "Es una decisión auditada y única. No puede retirarse en el mismo registro; para reemplazarla haría falta una identidad de fuente nueva.",
  "toolGrants.catalog.confirmAddTitle":
    "¿Añadir {source} a las fuentes confiables de la política?",
  "toolGrants.catalog.confirmAddEffect":
    "La fuente ya es confiable en el catálogo. Añadirla aquí permite nuevas concesiones automáticas según las disposiciones de clase.",
  "toolGrants.catalog.confirmRemoveTitle":
    "¿Quitar {source} de las fuentes confiables de la política?",
  "toolGrants.catalog.confirmRemoveEffect":
    "Los nuevos permisos de esta fuente dejan de concederse automáticamente. La confianza del catálogo no se retira y la fuente sigue visible como procedencia.",
  "toolGrants.catalog.reason": "Motivo de la decisión",
  "toolGrants.catalog.reasonHelp":
    "Obligatorio. Se guarda en la auditoría de la política o del catálogo.",
  "toolGrants.catalog.reasonRequired":
    "Introduce un motivo antes de confirmar.",
  "toolGrants.catalog.entriesTitle": "Entradas del catálogo ({count})",
  "toolGrants.catalog.entriesDescription":
    "Entradas inmutables de herramientas registradas por Core o un adaptador. Office no las edita en este candidato; una entrada de una fuente no confiable no puede concederse automáticamente.",
  "toolGrants.catalog.entriesEmpty":
    "No hay entradas registradas en el catálogo.",
  "toolGrants.catalog.tool": "Herramienta",
  "toolGrants.catalog.class": "Clase",
  "toolGrants.catalog.flags": "Indicadores",
  "toolGrants.catalog.roles": "Roles",
  "toolGrants.catalog.enabled": "Habilitada",
  "toolGrants.catalog.schema": "Alcance / esquema por defecto",
  "toolGrants.catalog.readOnly": "solo lectura",
  "toolGrants.catalog.mutating": "mutante",
  "toolGrants.catalog.sideEffects": "efectos secundarios",
  "toolGrants.catalog.registerTitle": "Registrar una fuente",
  "toolGrants.catalog.registerHelp":
    "El registro siempre crea una fuente no confiable. Confía en ella explícitamente después; Office nunca registra una fuente ya confiable.",
  "toolGrants.catalog.registerAction": "Registrar fuente no confiable",
  "toolGrants.catalog.registerConsequence":
    "Esto no confía en la fuente ni concede ninguna herramienta.",
  "toolGrants.catalog.sourceId": "Id de fuente",
  "toolGrants.catalog.sourceIdHelp":
    "Letras minúsculas, dígitos, punto, guion o guion bajo; debe empezar por letra o dígito; máximo 64 caracteres.",
  "toolGrants.catalog.displayName": "Nombre visible",
  "toolGrants.catalog.sourceUri": "URI HTTPS (opcional)",
  "toolGrants.catalog.sourceUriHelp":
    "Si existe, debe ser una URL HTTPS. Es procedencia, no un endpoint de ejecución.",
  "toolGrants.catalog.validation.sourceId":
    "Usa un id de fuente en minúsculas que empiece por letra o dígito y contenga solo letras, dígitos, punto, guion o guion bajo (máx. 64).",
  "toolGrants.catalog.validation.displayName": "Introduce un nombre visible.",
  "toolGrants.catalog.validation.displayNameLength":
    "El nombre visible debe tener como máximo 128 caracteres.",
  "toolGrants.catalog.validation.https":
    "La URI debe ser una URL HTTPS absoluta con host.",
  "toolGrants.catalog.validation.reason": "Introduce un motivo de registro.",
  "toolGrants.grants.title": "Permisos temporales",
  "toolGrants.grants.description":
    "Autoridad exacta emitida por Core y ligada a Campaña, rol, sesión, intento, unidad de trabajo, herramienta, fuente, clase, alcance y revisión de política. El TTL y el estado vienen de Core; Office no infiere la expiración.",
  "toolGrants.grants.loading": "Cargando permisos…",
  "toolGrants.grants.empty": "Ningún permiso coincide con estos filtros.",
  "toolGrants.grants.tableCaption": "Permisos temporales de herramientas",
  "toolGrants.grants.grant": "Permiso",
  "toolGrants.grants.campaign": "Campaña / intento",
  "toolGrants.grants.roleSession": "Rol / sesión",
  "toolGrants.grants.toolSource": "Herramienta / fuente",
  "toolGrants.grants.class": "Clase",
  "toolGrants.grants.scope": "Alcance",
  "toolGrants.grants.ttl": "TTL",
  "toolGrants.grants.state": "Estado",
  "toolGrants.grants.actions": "Acciones",
  "toolGrants.grants.policyRevision": "revisión de política {revision}",
  "toolGrants.grants.attempt": "intento {attempt}",
  "toolGrants.grants.workUnit": "unidad {unit}",
  "toolGrants.grants.issued": "emitido {date}",
  "toolGrants.grants.revoke": "Revocar",
  "toolGrants.grants.terminal": "Terminal",
  "toolGrants.grants.revoked":
    "Core revocó el permiso. Un intento nuevo necesita un permiso nuevo.",
  "toolGrants.grants.reason": "Motivo de revocación",
  "toolGrants.grants.reasonHelp":
    "Obligatorio. Se guarda en la auditoría append-only del permiso.",
  "toolGrants.grants.reasonRequired": "Introduce un motivo de revocación.",
  "toolGrants.grants.confirmRevokeTitle": "¿Revocar el permiso de {tool}?",
  "toolGrants.grants.confirmRevokeEffect":
    "Core mueve el permiso exacto a REVOKED. No puede restaurarse ni transferirse, y el intento afectado debe solicitar un permiso nuevo.",
  "toolGrants.grants.confirmRevokeIdentity":
    "Permiso {grant} · intento {attempt}",
  "toolGrants.grants.confirmRevokeAction": "Revocar permiso",
  "toolGrants.grantState.ACTIVE": "Activo",
  "toolGrants.grantState.CONSUMED": "Consumido",
  "toolGrants.grantState.EXPIRED": "Expirado",
  "toolGrants.grantState.REVOKED": "Revocado",
  "toolGrants.filters.campaignId": "Id de Campaña",
  "toolGrants.filters.attemptId": "Id de intento",
  "toolGrants.filters.toolId": "Id de herramienta",
  "toolGrants.filters.state": "Estado del permiso",
  "toolGrants.filters.allStates": "Todos los estados",
  "toolGrants.filters.apply": "Aplicar filtros",
  "toolGrants.filters.clear": "Limpiar filtros",
  "toolGrants.owner.title": "Solicitudes del Owner",
  "toolGrants.owner.description":
    "Adquisiciones NETWORK y SECRETS pendientes. La aprobación emite un permiso temporal para el intento exacto; la denegación deja la herramienta no disponible.",
  "toolGrants.owner.authorityNote":
    "NETWORK y SECRETS requieren al Owner por defecto. Un permiso de herramienta nunca concede autorización de entrega, PR o merge.",
  "toolGrants.owner.stateFilter": "Estado de la decisión",
  "toolGrants.owner.tableCaption": "Solicitudes del Owner de herramientas",
  "toolGrants.owner.request": "Solicitud",
  "toolGrants.owner.campaign": "Campaña",
  "toolGrants.owner.toolClass": "Herramienta / clase",
  "toolGrants.owner.scope": "Alcance solicitado",
  "toolGrants.owner.policy": "Política",
  "toolGrants.owner.expiry": "Expira",
  "toolGrants.owner.state": "Estado",
  "toolGrants.owner.actions": "Acciones",
  "toolGrants.owner.created": "creada {date}",
  "toolGrants.owner.anyTool": "Cualquier herramienta compatible",
  "toolGrants.owner.policyRevision": "revisión de política {revision}",
  "toolGrants.owner.decided": "por {actor} el {date}",
  "toolGrants.owner.approve": "Aprobar",
  "toolGrants.owner.deny": "Denegar",
  "toolGrants.owner.terminal": "Decidida",
  "toolGrants.owner.loading": "Cargando solicitudes del Owner…",
  "toolGrants.owner.empty":
    "Ninguna solicitud del Owner coincide con este estado.",
  "toolGrants.owner.reason": "Motivo de la decisión",
  "toolGrants.owner.reasonHelp":
    "Obligatorio. Se guarda en el registro append-only de la solicitud del Owner.",
  "toolGrants.owner.reasonRequired": "Introduce un motivo de decisión.",
  "toolGrants.owner.confirmApproveTitle":
    "¿Aprobar acceso del Owner para {tool}?",
  "toolGrants.owner.confirmApproveEffect":
    "Core revalida el intento exacto y la revisión de política actual, y luego emite un permiso temporal con el TTL de la política. No puede superar el techo.",
  "toolGrants.owner.confirmDenyTitle": "¿Denegar acceso del Owner para {tool}?",
  "toolGrants.owner.confirmDenyEffect":
    "Core registra DENIED. El rol solicitante conserva solo sus otras herramientas utilizables y esta herramienta sigue no disponible.",
  "toolGrants.owner.deliveryNote":
    "Esta decisión no concede autorización de entrega, PR o merge. Esos efectos conservan su propia autorización.",
  "toolGrants.owner.policyRaceNote":
    "Si la revisión de política cambió después de crear la solicitud, Core falla la aprobación de forma cerrada con AGENT_TOOL_POLICY_REVISION_CHANGED.",
  "toolGrants.owner.confirmApproveAction": "Aprobar solicitud",
  "toolGrants.owner.confirmDenyAction": "Denegar solicitud",
  "toolGrants.owner.approvedGrantNotice":
    "Core aprobó la solicitud y devolvió un permiso temporal.",
  "toolGrants.owner.approvedNoGrantNotice":
    "Core registró la aprobación del Owner, pero esta respuesta no devolvió ningún permiso. Office no afirma que se haya emitido un permiso.",
  "toolGrants.owner.unknownDecisionNotice":
    "Core devolvió un estado de decisión que Office no reconoce. Actualiza antes de actuar.",
  "toolGrants.owner.deniedNotice":
    "Core denegó la solicitud. La herramienta sigue no disponible.",
  "toolGrants.ownerState.PENDING": "Pendiente",
  "toolGrants.ownerState.APPROVED": "Aprobada",
  "toolGrants.ownerState.DENIED": "Denegada",
  "toolGrants.ownerState.EXPIRED": "Expirada",
  "toolGrants.requests.loading": "Cargando solicitudes de adquisición…",
  "toolGrants.requests.empty":
    "No hay solicitudes de adquisición registradas para esta Campaña.",
  "toolGrants.requests.tableCaption":
    "Solicitudes de adquisición de herramientas",
  "toolGrants.requests.request": "Solicitud",
  "toolGrants.requests.roleAttempt": "Rol / intento",
  "toolGrants.requests.toolClass": "Herramienta / clase",
  "toolGrants.requests.scope": "Alcance solicitado",
  "toolGrants.requests.state": "Estado",
  "toolGrants.requests.policy": "Política / permiso",
  "toolGrants.requests.updated": "Actualizada",
  "toolGrants.requests.attempt": "intento {attempt}",
  "toolGrants.requests.anyTool": "Cualquier herramienta compatible",
  "toolGrants.requests.replans": "{count} replanificaciones registradas",
  "toolGrants.requests.policyRevision": "revisión de política {revision}",
  "toolGrants.requests.grant": "permiso {grant}",
  "toolGrants.requests.ownerRequest": "Solicitud del Owner {request}",
  "toolGrants.requests.replanNote":
    "Core registró REPLAN_REQUIRED. La replanificación de Lead/Planner es propiedad de Core; esta proyección no expone un id de handoff de replanificación.",
  "toolGrants.requests.replanNoteHandoff":
    "Core registró REPLAN_REQUIRED y despachó el handoff de replanificación {handoff}. La ejecución de Lead/Planner sigue siendo propiedad de Core.",
  "toolGrants.requests.escalatedNote":
    "Core registró ESCALATED tras las replanificaciones acotadas. Esta proyección no inventa un handoff ni una aprobación.",
  "toolGrants.requestState.REPLAN_REQUIRED": "Replanificación requerida",
  "toolGrants.requestState.AUTO_GRANTED": "Concedida automáticamente",
  "toolGrants.requestState.OWNER_PENDING": "Pendiente del Owner",
  "toolGrants.requestState.ESCALATED": "Escalada",
  "toolGrants.requestState.BLOCKED": "Bloqueada",
  "toolGrants.requestState.RESOLVED": "Resuelta",
  "toolGrants.requestState.DENIED": "Denegada",
  "toolGrants.runtime.grantsTitle": "Permisos de herramientas de esta Campaña",
  "toolGrants.runtime.grantsDescription":
    "Permisos temporales que Core emitió para los intentos exactos de esta Campaña. La lista se lee de Core; Office no infiere TTL ni estado.",
  "toolGrants.runtime.grantAuthorityNote":
    "Un permiso autoriza una llamada de herramienta para un intento exacto. Nunca concede autorización de entrega, PR o merge.",
  "toolGrants.runtime.grantsEmpty":
    "No hay permisos temporales registrados para esta Campaña.",
  "toolGrants.runtime.stateFilter": "Estado del permiso",
  "toolGrants.runtime.requestsTitle":
    "Solicitudes de adquisición de herramientas",
  "toolGrants.runtime.requestsDescription":
    "Solicitudes registradas cuando el plan congelado necesitó una herramienta fuera del conjunto compilado de la sesión. Core registra el estado; el modelo nunca selecciona una herramienta.",
  "toolGrants.runtime.requestsEmpty":
    "No hay solicitudes de adquisición registradas para esta Campaña.",
  "toolGrants.runtime.ownerTitle": "Aprobaciones del Owner para esta Campaña",
  "toolGrants.runtime.ownerDescription":
    "Solicitudes NETWORK y SECRETS registradas para esta Campaña. La aprobación emite un permiso temporal para el intento exacto.",
  "toolGrants.runtime.ownerAuthorityNote":
    "La aprobación del Owner no concede autorización de entrega, PR o merge y no amplía el techo de TTL de la política.",
  "toolGrants.runtime.ownerEmpty":
    "No hay solicitudes del Owner registradas para esta Campaña.",
  "campaignDetail.attention.progressHold":
    "{count} retenciones de progreso abiertas",
  "campaignDetail.attention.progressHoldOne": "1 retención de progreso abierta",
  "campaignProgress.title": "Retenciones de progreso",
  "campaignProgress.description":
    "La supervisión determinista del progreso retuvo las unidades de trabajo de esta Campaña. Resolver una retención registra la decisión del operador: OPERATOR y VERIFIED_CHANGE reencolan el último intento bloqueado; CANCELLED lo deja bloqueado.",
  "campaignProgress.summary":
    "{open} retención(es) abierta(s) en {tracked} unidad(es) de trabajo supervisada(s)",
  "campaignProgress.empty":
    "No hay retenciones de progreso abiertas registradas para esta Campaña.",
  "campaignProgress.error.load":
    "El estado de progreso no está disponible. La vista de la Campaña sigue cargada sin datos de retención.",
  "campaignProgress.error.resolve":
    "No se pudo resolver la retención de progreso.",
  "campaignProgress.hold.workItem": "Unidad de trabajo {id}",
  "campaignProgress.hold.created": "Creada {date}",
  "campaignProgress.hold.checkpoint": "Punto de control {id}",
  "campaignProgress.form.label":
    "Resolver retención para la unidad de trabajo {id}",
  "campaignProgress.form.resolution": "Resolución",
  "campaignProgress.form.operator":
    "OPERATOR — reencolar el último intento bloqueado",
  "campaignProgress.form.verified":
    "VERIFIED_CHANGE — reencolar tras un avance externo verificado",
  "campaignProgress.form.cancelled": "CANCELLED — mantener la unidad bloqueada",
  "campaignProgress.form.reason": "Motivo de la resolución",
  "campaignProgress.form.reasonPlaceholder":
    "¿Por qué se resuelve esta retención?",
  "campaignProgress.form.reasonRequired":
    "Se requiere un motivo de resolución de hasta 2000 caracteres.",
  "campaignProgress.form.submit": "Resolver retención",
  "campaignProgress.form.resolving": "Resolviendo…",
  "campaignProgress.notice.resolved":
    "Retención de progreso resuelta: {resolution}.",
  "campaignProgress.tracked.title":
    "Unidades de trabajo con progreso supervisado",
  "campaignProgress.tracked.item":
    "{id}: {stagnant} estancada(s), {replans} replanificación(es) fallida(s), {advances} avance(s) verificado(s)",
  "agentRoles.reviewer.title": "Especializaciones del revisor",
  "agentRoles.reviewer.description":
    "Un único rol revisor usa una ruta base. Cada especialización hereda la ruta base salvo que un override explícito seleccione su propio proveedor, modelo y razonamiento.",
  "agentRoles.reviewer.baseRoute": "Ruta base del revisor",
  "agentRoles.reviewer.baseSummary":
    "{provider}/{model} · razonamiento {thinking}",
  "agentRoles.reviewer.notExposed":
    "Core no expuso overrides de especialización del revisor. No se asume ningún override; cada especialización hereda la ruta base del revisor.",
  "agentRoles.reviewer.specialization": "Especialización",
  "agentRoles.reviewer.effectiveRoute": "Ruta efectiva",
  "agentRoles.reviewer.source": "Origen",
  "agentRoles.reviewer.provider": "Proveedor",
  "agentRoles.reviewer.model": "Modelo",
  "agentRoles.reviewer.thinking": "Razonamiento",
  "agentRoles.reviewer.override": "Override explícito",
  "agentRoles.reviewer.inherited": "Hereda la ruta base",
  "agentRoles.reviewer.overrideSummary":
    "Override {provider}/{model} · razonamiento {thinking}",
  "agentRoles.reviewer.inheritedSummary":
    "Hereda {provider}/{model} · razonamiento {thinking}",
  "agentRoles.reviewer.saveOverride": "Guardar override",
  "agentRoles.reviewer.saving": "Guardando override…",
  "agentRoles.reviewer.clearOverride": "Quitar override",
  "agentRoles.reviewer.clearing": "Quitando override…",
  "agentRoles.reviewer.saved": "Override guardado en la revisión {revision}.",
  "agentRoles.reviewer.cleared": "Override eliminado; hereda la ruta base.",
  "agentRoles.reviewer.routeRequired":
    "Selecciona un proveedor y un modelo configurados antes de guardar el override.",
  "agentRoles.reviewer.specialization.functional": "Funcional",
  "agentRoles.reviewer.specialization.architecture": "Arquitectura",
  "agentRoles.reviewer.specialization.code_quality": "Calidad de código",
  "agentRoles.reviewer.specialization.security": "Seguridad",
  "agentRoles.reviewer.specialization.testing": "Pruebas",
  "agentRoles.reviewer.specialization.operability": "Operabilidad",
  "agentRoles.supervisor.alwaysActive":
    "La supervisión de operación está siempre activa. Esta política selecciona disparadores, límites y modo de intervención; no puede desactivar la supervisión.",
  "execProfiles.routeSourceNote":
    "Las rutas de modelo viven en Agentes → agents.routes. Los perfiles de ejecución contienen solo política: operations, progress, autoStart y reviewPolicy.",
  "execProfiles.table.reviewPolicy": "Política de revisión",
  "execProfiles.state.notReported": "estado no informado",
  "execProfiles.reviewPolicy.title": "Política de revisión",
  "execProfiles.reviewPolicy.hint":
    "La política del Owner solo puede endurecer el piso determinista de revisión de Core; no puede bajar el modo requerido ni eliminar especializaciones obligatorias.",
  "execProfiles.reviewPolicy.missing":
    "Core no informó reviewPolicy para esta revisión. El editor inicializa el valor por defecto del contrato; guardar escribe un reviewPolicy explícito.",
  "execProfiles.reviewPolicy.minimumMode": "Modo mínimo del revisor",
  "execProfiles.reviewPolicy.modeHelp":
    "Los cambios ELEVATED, CRITICAL, FORMAL_SPEC, de seguridad, schema y contrato público siempre requieren INDEPENDENT.",
  "execProfiles.reviewPolicy.specializations":
    "Especializaciones requeridas del revisor",
  "execProfiles.reviewPolicy.none": "sin especialización obligatoria",
  "execProfiles.reviewPolicy.unavailable": "política de revisión no informada",
  "execProfiles.reviewPolicy.summary":
    "{mode} · {count} especialización(es): {specializations}",
  "execProfiles.reviewPolicy.mode.COMBINED": "Combinada",
  "execProfiles.reviewPolicy.mode.INDEPENDENT": "Independiente",
  "execProfiles.reviewPolicy.specialization.functional": "Funcional",
  "execProfiles.reviewPolicy.specialization.architecture": "Arquitectura",
  "execProfiles.reviewPolicy.specialization.code_quality": "Calidad de código",
  "execProfiles.reviewPolicy.specialization.security": "Seguridad",
  "execProfiles.reviewPolicy.specialization.testing": "Pruebas",
  "execProfiles.reviewPolicy.specialization.operability": "Operabilidad",
  "execProfiles.editor.routesMoved":
    "Las rutas de modelo se configuran por rol en Agentes → agents.routes, no en un perfil de ejecución.",
  "execProfiles.operations.title": "Límites técnicos de operación",
  "home.profile.reviewPolicy": "Política de revisión",
  "home.profile.autoStart": "Inicio autónomo",
  "home.profile.autoStartValue": "{enabled} · clases de riesgo {risks}",
  "home.profile.noSpecializations": "sin especialización obligatoria",
  "home.profile.notReported": "no informado por Core",
  "home.profile.none": "ninguna",
  "runtime.filters.roleTriage": "Triaje",
  "runtime.filters.rolePlanner": "Planificador",
  "runtime.filters.roleSpecManager": "Gestor de especificación",
  "runtime.filters.roleExplorer": "Explorador",
  "runtime.filters.roleLibrarian": "Bibliotecario",
  "runtime.filters.roleImplementer": "Implementador",
  "runtime.filters.roleRepairer": "Reparador",
  "runtime.filters.roleReviewer": "Revisor",
  "runtime.filters.roleOperationManager": "Gestor de operación",
  "runtime.policy.reviewer": "Llamadas al modelo revisor",
  "agentRuntime.sessions.promptBundle": "Bundle de prompt {revision} · {hash}",
  "agentRuntime.sessions.outputSchema": "Schema de salida {schema} · {hash}",
  "agentRuntime.sessions.skills": "Skills: {skills}",
  "agentRuntime.sessions.reviewer": "Revisor: {reviewer}",
  "agentRuntime.sessions.action": "Acción: {action}",
  "agentRuntime.handoffs.reviewerMode": "Especialización del revisor",
  "agentRuntime.handoffs.reviewerModeValue": "{mode} · {specialization}",
  "agentRuntime.handoffs.independence": "Independencia",
  "agentRuntime.handoffs.independent": "Revisión independiente",
  "agentRuntime.handoffs.notIndependent":
    "Revisión combinada (independent=false)",
  "agentRuntime.usage.definitionRevision": "revisión de definición {revision}",
  "skills.advisoryBoundary":
    "Los skills son contexto no confiable y advisory. Nunca otorgan tools, rutas, scope, presupuesto ni comandos; la autoridad de Core y los checks congelados del ActionSpec siguen siendo la autoridad.",
  "skills.gaps.title": "Brechas de conocimiento y skills",
  "skills.gaps.description":
    "KnowledgeGap significa que falta conocimiento externo no disponible. SkillGap significa que no existe una SkillRevision ACTIVE, compatible, fresca, licenciada, no revocada y en scope.",
  "skills.gaps.unavailable":
    "Core no devolvió una proyección de brechas para esta vista.",
  "skills.gaps.knowledge": "KnowledgeGap",
  "skills.gaps.skills": "SkillGap",
  "skills.gaps.none": "No se informa ninguna brecha.",
  "skills.gaps.query": "Consulta",
  "skills.gaps.library": "Librería",
  "skills.gaps.evidence": "Evidencia",
  "skills.scope": "Scope",
  "skills.status": "Estado",
  "skills.contentHash": "Hash de contenido",
  "skills.freshness": "Frescura",
  "skills.reviewAfter": "Revisar después de {date}",
  "skills.createdAt": "Creado",
  "skills.supersedes": "Reemplaza a",
  "skills.initialRevision": "revisión inicial",
  "skills.compatibility": "Compatibilidad",
  "skills.none": "ninguna",
  "skills.sources": "Fuentes y procedencia",
  "skills.sources.none": "No hay referencias de fuente registradas.",
  "skills.refreshRevision.action": "Refrescar revisión",
  "skills.refreshRevision.unavailable":
    "La creación de una revisión sucesora aún no está expuesta por la API de Core. Las revisiones existentes y los pins de sesiones activas permanecen inmutables.",
  "skills.promote.blocked.status":
    "Solo las revisiones ACTIVE pueden promoverse.",
  "skills.promote.blocked.uses":
    "La promoción requiere dos usos exitosos verificados.",
  "skills.promote.blocked.license":
    "La promoción requiere una licencia revisada.",
  "skills.promote.blocked.review":
    "La promoción está bloqueada por una revisión semanal vencida.",
  "skills.promote.blocked.expired":
    "Una revisión caducada no puede promoverse.",
  "knowledge.gaps.title": "Brechas de conocimiento y skills",
  "knowledge.gaps.unavailable":
    "Core no devolvió detalles de brechas para esta solicitud.",
  "knowledge.gaps.last": "Último KnowledgeGap: {library} ({code}).",
  "knowledge.skill.revision": "Revisión del skill",
  "knowledge.skill.reviewAfter": "Revisar después de",
  "knowledge.skill.provenance": "Procedencia",
  "knowledge.skill.license": "Licencia",
  "knowledge.skill.contentHash": "Hash de contenido",
  "knowledge.skill.missing":
    "No hay ninguna revisión de skill asociada a este knowledge pack.",
  "skills.immutableNote":
    "Las revisiones de skill son inmutables y append-only. Un refresco crea una nueva revisión con supersedesRevisionId; las revisiones antiguas y los pins de sesiones activas no se tocan.",
  "agentRuntime.handoffs.reviewerModeMissing":
    "Especialización del revisor no registrada por Core.",
};
