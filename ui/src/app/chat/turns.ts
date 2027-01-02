import type { CallProblem } from '../generated/CallProblem';
import type { Message } from '../generated/Message';
import type { RefusalReason } from '../generated/RefusalReason';
import type { TurnRefusal } from '../generated/TurnRefusal';
import type { TurnStatus } from '../generated/TurnStatus';

/** A question and its reply. */
export interface Turn {
  id: string;
  status: TurnStatus;
  question: Message | null;
  /** Replies that were asked again. */
  earlier: Message[];
  reply: Message | null;
  /** Why the first model could not answer, if another one took its place. */
  replaced: CallProblem | null;
  /** Why there was no call, if the core still knows it. */
  refusal: RefusalReason | null;
}

export function toTurns(messages: Message[], refusal: TurnRefusal | null): Turn[] {
  const turns: Turn[] = [];
  for (const message of messages) {
    let turn = turns.at(-1);
    if (turn?.id !== message.turn_id) {
      turn = {
        id: message.turn_id,
        status: message.turn_status,
        question: null,
        earlier: [],
        reply: null,
        replaced: null,
        refusal: refusal?.turn_id === message.turn_id ? refusal.reason : null,
      };
      turns.push(turn);
    }
    turn.status = message.turn_status;
    // The core says who wrote it. The text never decides it.
    if (message.author === 'user') {
      turn.question = message;
    } else {
      const before = turn.reply?.call;
      // The other one can also be tried more than once.
      if (!message.call?.instead_of) turn.replaced = null;
      else if (!before?.instead_of) turn.replaced = before?.error ?? null;
      if (turn.reply?.parts.length) turn.earlier.push(turn.reply);
      turn.reply = message;
    }
  }
  return turns;
}

/** The turns that used other instructions than the one before. */
export function withNewInstructions(turns: Turn[]): Set<string> {
  const changed = new Set<string>();
  let before: number | undefined;
  for (const turn of turns) {
    const call = turn.reply?.call;
    if (!call) continue;
    const now = call.instructions ?? 0;
    if (before !== undefined && now !== before) changed.add(turn.id);
    before = now;
  }
  return changed;
}
