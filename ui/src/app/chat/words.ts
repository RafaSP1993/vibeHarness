import type { CallProblem } from '../generated/CallProblem';
import type { RefusalReason } from '../generated/RefusalReason';
import type { Section } from '../generated/Section';
import type { Turn } from './turns';

/** Why a turn did not end well, and the screen that solves it. */
export interface Ending {
  text: string;
  section?: Section;
}

const PROBLEMS: Record<CallProblem, Ending> = {
  rate_limit: { text: 'El proveedor no acepta más peticiones por ahora. Espera un poco.' },
  overloaded: { text: 'El proveedor está saturado. Espera un poco.' },
  timeout: { text: 'El proveedor ha tardado demasiado en responder.' },
  network: {
    text: 'No se ha podido conectar. Comprueba tu internet, o abre Ollama si el modelo es de este ordenador.',
  },
  context_too_long: { text: 'La conversación ya no cabe en el modelo. Empieza una nueva.' },
  auth: { text: 'Falta la clave del proveedor, o no es válida.', section: 'keys' },
  billing: { text: 'Tu cuenta del proveedor no tiene saldo o un pago. Revísalo en su web.' },
  invalid_request: {
    text: 'El proveedor no ha aceptado la petición. Si el modelo es de este ordenador, comprueba que sigue en Ollama.',
  },
  content_policy: { text: 'El proveedor no permite este contenido. Escríbelo de otra manera.' },
};

const REFUSALS: Record<RefusalReason, Ending> = {
  turn_calls: { text: 'Esta respuesta ya ha usado todas sus llamadas.', section: 'limits' },
  turn_cost: { text: 'Pasaría tu límite de gasto por respuesta.', section: 'limits' },
  day_cost: { text: 'Has llegado a tu límite de gasto de hoy.', section: 'limits' },
  storage: { text: 'No se han podido guardar los datos. Comprueba que queda sitio en el disco.' },
  context_too_large: {
    text: 'La conversación no cabe en este modelo. Elige otro más grande o empieza una nueva.',
  },
  model_not_available: { text: 'Ese modelo ya no está disponible. Elige otro.' },
  provider_not_allowed: {
    text: 'Este proyecto no permite enviar nada al proveedor de ese modelo. Elige otro modelo.',
    section: 'providers',
  },
};

/** What the user has to know about the end of a turn, or `null` if it ended well. */
export function endingOf(turn: Turn): Ending | null {
  const call = turn.reply?.call;
  switch (turn.status) {
    case 'running':
      return null;
    case 'stopped':
      return { text: 'Has detenido esta respuesta.' };
    case 'interrupted':
      return { text: 'La app se cerró antes de terminar esta respuesta.' };
    case 'failed':
      if (turn.refusal) return REFUSALS[turn.refusal];
      if (call?.error && turn.replaced) {
        // The user chose the first one, so its problem is the one to solve.
        const { text, section } = PROBLEMS[turn.replaced];
        return { text: `${text} Tampoco ha podido responder ${call.model}.`, section };
      }
      if (call?.error) return PROBLEMS[call.error];
      return { text: 'No se ha podido terminar esta respuesta.' };
    case 'completed':
      if (call?.end === 'max_output') {
        return { text: 'La respuesta se ha cortado porque ha llegado al tamaño máximo.' };
      }
      if (call?.end === 'context_full') {
        return {
          text: 'La respuesta se ha cortado porque la conversación ya no cabe en el modelo.',
        };
      }
      if (call?.end === 'refused') return { text: 'El modelo no ha querido responder.' };
      return null;
  }
}

export function waitingFor(retrying: { problem: CallProblem; seconds: number }): string {
  return `${PROBLEMS[retrying.problem].text} Se intenta otra vez en ${retrying.seconds} s.`;
}

const whole = new Intl.NumberFormat('es', { useGrouping: true, maximumFractionDigits: 0 });
const tenths = new Intl.NumberFormat('es', { maximumFractionDigits: 1 });
const cents = new Intl.NumberFormat('es', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const small = new Intl.NumberFormat('es', { maximumSignificantDigits: 2 });

/** Short, to read. Under a cent, it shows two digits that are not zero. */
export function money(micros: number): string {
  const dollars = micros / 1_000_000;
  const text = dollars > 0 && dollars < 0.01 ? small.format(dollars) : cents.format(dollars);
  return `${text} $`;
}

export function tokens(count: number): string {
  return `${whole.format(count)} ${count === 1 ? 'token' : 'tokens'}`;
}

export function duration(ms: number): string {
  const seconds = ms / 1000;
  if (seconds < 60) return `${tenths.format(seconds)} s`;
  const all = Math.round(seconds);
  return `${Math.floor(all / 60)} min ${all % 60} s`;
}
