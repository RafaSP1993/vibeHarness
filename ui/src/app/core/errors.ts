import type { AppError } from '../generated/AppError';

export interface Problem {
  explanation: string;
  detail: string;
}

const EXPLANATIONS: Partial<Record<string, string>> = {
  database_too_new:
    'Una versión más nueva de la app creó los datos. Instala la última versión para abrirlos.',
  database_damaged: 'La base de datos está dañada. No se ha borrado ni cambiado nada.',
  database_unavailable: 'No se puede usar la base de datos. Cierra la app y vuelve a abrirla.',
  window_unavailable: 'No se ha podido abrir la ventana protegida. Vuelve a intentarlo.',
  link_not_opened: 'No se ha podido abrir el enlace en el navegador.',
  question_busy: 'Hay otra pregunta abierta, o la acabas de cerrar. Espera unos segundos.',
  restore_not_finished:
    'No se ha podido terminar de restaurar la copia. Tus datos están completos: cierra la app y vuelve a abrirla.',
  backup_before_update_failed:
    'Esta versión tiene que cambiar la base de datos y antes no ha podido copiarla. No se ha cambiado nada. Mira si queda espacio en el disco y vuelve a abrir la app.',
  backup_folder_missing:
    'La carpeta de las copias no está. Si está en otro disco, conéctalo, o elige otra carpeta.',
  backup_folder_not_writable: 'No se puede escribir en esa carpeta. Elige otra.',
  backup_not_found: 'Esa copia ya no existe.',
  backup_needs_recovery:
    'Esta copia se hizo con otra clave. Escribe la clave de recuperación que guardaste.',
  backup_bad_recovery: 'La clave de recuperación no es correcta. Revisa si falta algún carácter.',
  backup_too_new: 'La copia es de una versión más nueva de la app. Instala la última versión.',
  backup_damaged: 'La copia está dañada y no se puede usar. Tus datos no han cambiado.',
  backup_failed: 'No se ha podido hacer la copia. Mira si queda espacio en el disco.',
  key_store_unavailable:
    'Windows no deja usar su almacén de claves. Cierra la app, vuelve a abrirla e inténtalo otra vez.',
  validation_failed: 'Hay un dato que no es válido. Revísalo y vuelve a intentarlo.',
  turn_running: 'El modelo todavía está respondiendo. Espera a que termine o detenlo.',
  turn_not_retryable: 'Esta respuesta ya no se puede pedir otra vez.',
  model_not_available: 'Ese modelo ya no está disponible. Elige otro.',
  provider_not_allowed:
    'Este proyecto no permite enviar nada al proveedor de ese modelo. Elige otro modelo.',
  fallback_not_allowed: 'El modelo de reserva tiene que ser de un proveedor permitido.',
  local_server_closed: 'Ollama no está abierto en este ordenador. Ábrelo y vuelve a intentarlo.',
  local_model_in_cloud:
    'Ese modelo no funciona en este ordenador: Ollama lo usa en su nube. No se ha guardado.',
  queue_full: 'Ya hay 10 mensajes en espera. Espera a que se envíe alguno, o quita uno.',
  already_sent: 'Ese mensaje ya se ha enviado.',
  version_conflict: 'Ha cambiado en otro sitio mientras lo editabas. No se ha guardado nada.',
  last_project: 'Es el único proyecto que queda, y tiene que haber uno.',
  text_too_long: 'El texto es demasiado largo. Acórtalo.',
  message_too_large: 'El mensaje es demasiado largo. Divídelo en varios.',
  context_too_large: 'La conversación ya no cabe en el modelo. Empieza una nueva.',
  app_closing: 'La app se está cerrando. El mensaje no se ha enviado.',
  not_found: 'Lo que buscas ya no existe.',
  approval_expired: 'La petición ha caducado. No se ha permitido nada.',
  approval_not_found: 'La petición ya no existe. No se ha permitido nada.',
  approval_not_pending: 'La petición ya estaba decidida. No ha cambiado nada.',
  approval_changed: 'La petición no es la que se mostraba. No se ha permitido nada.',
  domain_not_applicable: 'Esta acción no envía datos a ningún sitio que se pueda permitir.',
};

function isAppError(error: unknown): error is AppError {
  return typeof error === 'object' && error !== null && 'code' in error && 'message' in error;
}

/** Turns any error into words for the user. */
export function explain(error: unknown): Problem {
  const known = isAppError(error) ? EXPLANATIONS[error.code] : undefined;
  return {
    explanation: known ?? 'Ha ocurrido un error inesperado.',
    detail: isAppError(error) ? error.message : String(error),
  };
}
