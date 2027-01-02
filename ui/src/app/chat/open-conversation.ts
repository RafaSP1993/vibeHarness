import { DestroyRef, Injectable, computed, inject, signal } from '@angular/core';
import { CoreService } from '../core/core.service';
import { Problem, explain } from '../core/errors';
import { newId } from '../core/ids';
import { UpdatesService } from '../core/updates.service';
import type { CallProblem } from '../generated/CallProblem';
import type { ChatUpdate } from '../generated/ChatUpdate';
import type { LiveReply } from '../generated/LiveReply';
import type { Message } from '../generated/Message';
import type { QuotePlace } from '../generated/QuotePlace';
import type { TurnRefusal } from '../generated/TurnRefusal';
import type { WaitingMessage } from '../generated/WaitingMessage';
import { toTurns, withNewInstructions } from './turns';

type PartUpdate = Extract<ChatUpdate, { type: 'part_started' | 'part_delta' }>;

/**
 * The conversation on the screen. What the core saved is the truth, and the updates only add the
 * text of the reply that is being written. The order is in `api-contract.md`, section 5.
 */
@Injectable()
export class OpenConversation {
  private readonly core = inject(CoreService);
  private readonly updates = inject(UpdatesService);

  readonly id = signal<string | null>(null);
  readonly loaded = signal(false);
  readonly older = signal<string | null>(null);
  private readonly refused = signal<Problem | null>(null);
  private readonly unread = signal<Problem | null>(null);
  readonly problem = computed(() => this.refused() ?? this.unread());
  /** The turn that the user has just asked for. */
  readonly asked = signal<string | null>(null);
  readonly retrying = signal<{ problem: CallProblem; seconds: number } | null>(null);
  private readonly saved = signal<Message[]>([]);
  private readonly live = signal<LiveReply | null>(null);
  /** The messages that wait their turn. */
  readonly waiting = signal<WaitingMessage[]>([]);
  private readonly refusal = signal<TurnRefusal | null>(null);

  readonly turns = computed(() => {
    const live = this.live();
    const messages = this.saved().map((message) =>
      message.id === live?.message_id ? { ...message, parts: live.parts } : message,
    );
    return toTurns(messages, this.refusal());
  });
  readonly instructed = computed(() => withNewInstructions(this.turns()));
  readonly running = computed(() => {
    const last = this.turns().at(-1);
    return last?.status === 'running' ? last.id : null;
  });

  private reading: Promise<void> | null = null;
  /** Something changed while it was reading. */
  private again = false;
  private held: PartUpdate[] = [];
  /** Sent, but not accepted yet. The same message again must have the same identifier. */
  private pending: { id: string; content: string } | null = null;
  private created: { id: string; project: string; model: string } | null = null;
  private retryingTurn = false;

  constructor() {
    const stop = this.updates.listen((update) => this.receive(update));
    inject(DestroyRef).onDestroy(stop);
  }

  /** Without an identifier, a new conversation. It is created with its first message. */
  async open(id: string | null): Promise<void> {
    this.id.set(id);
    this.saved.set([]);
    this.live.set(null);
    this.waiting.set([]);
    this.refusal.set(null);
    this.older.set(null);
    this.retrying.set(null);
    this.refused.set(null);
    this.unread.set(null);
    this.asked.set(null);
    this.loaded.set(id === null);
    this.held = [];
    this.pending = null;
    this.created = null;
    try {
      await this.updates.watch(id === null ? [] : [id]);
    } catch (error) {
      if (this.id() === id) this.refused.set(explain(error));
    }
    if (this.id() === id) await this.read();
  }

  /** Says in which conversation the core accepted the message, if it did. */
  async send(
    text: string,
    projectId: string,
    modelId: string,
    quotes: QuotePlace[] = [],
  ): Promise<string | null> {
    this.refused.set(null);
    const from = this.id();
    try {
      let id = from;
      if (id === null) {
        // The core refuses the same identifier in another project or with another model.
        const { created } = this;
        const same = created?.project === projectId && created.model === modelId;
        const wanted = same ? created : { id: newId(), project: projectId, model: modelId };
        this.created = wanted;
        id = (await this.core.createConversation(wanted.id, projectId, modelId)).id;
      }
      const content = JSON.stringify([id, text, quotes, modelId]);
      let message = this.pending;
      if (message?.content !== content) message = { id: newId(), content };
      this.pending = message;
      const turn = await this.core.sendMessage(message.id, id, text, quotes, modelId || null);
      if (this.id() !== from) return id;
      this.pending = null;
      if (from === null) await this.open(id);
      else await this.read();
      if (this.id() === id) this.asked.set(turn);
      return id;
    } catch (error) {
      if (this.id() === from) this.refused.set(explain(error));
      return null;
    }
  }

  stop(): Promise<void> {
    const turn = this.running();
    return this.attempt(() => (turn ? this.core.stopTurn(turn) : Promise.resolve()));
  }

  /** Says if the core accepted the text. */
  async edit(id: string, version: number, text: string): Promise<boolean> {
    let saved = false;
    await this.attempt(async () => {
      await this.core.editWaiting(id, version, text);
      saved = true;
    });
    return saved;
  }

  remove(id: string): Promise<void> {
    return this.attempt(() => this.core.removeWaiting(id));
  }

  sendNow(id: string): Promise<void> {
    return this.attempt(() => this.core.sendNow(id));
  }

  /** Reads the older messages until this one, and says if it found it. */
  async bring(messageId: string): Promise<boolean> {
    const id = this.id();
    while (!this.message(messageId)) {
      const cursor = this.older();
      if (cursor === null) return false;
      await this.showOlder();
      if (this.id() !== id || this.older() === cursor) return false;
    }
    return true;
  }

  message(id: string): Message | undefined {
    return this.saved().find((one) => one.id === id);
  }

  async retry(turnId: string, modelId: string): Promise<void> {
    if (this.retryingTurn) return;
    this.retryingTurn = true;
    const id = this.id();
    await this.attempt(() => this.core.retryTurn(turnId, modelId || null));
    this.retryingTurn = false;
    if (this.id() === id && !this.refused()) this.asked.set(turnId);
  }

  async showOlder(): Promise<void> {
    const id = this.id();
    const cursor = this.older();
    if (id === null || cursor === null) return;
    try {
      const page = await this.core.messages(id, cursor);
      if (this.id() !== id || this.older() !== cursor) return;
      this.saved.update((messages) => [...page.items, ...messages]);
      this.older.set(page.next_cursor);
    } catch (error) {
      if (this.id() === id) this.refused.set(explain(error));
    }
  }

  private async attempt(work: () => Promise<void>): Promise<void> {
    const id = this.id();
    this.refused.set(null);
    try {
      await work();
    } catch (error) {
      if (this.id() === id) this.refused.set(explain(error));
    }
    await this.read();
  }

  /** Reads what is saved. If something changes meanwhile, it reads again. */
  private read(): Promise<void> {
    this.again = true;
    this.reading ??= this.readAll().finally(() => (this.reading = null));
    return this.reading;
  }

  private async readAll(): Promise<void> {
    while (this.again) {
      this.again = false;
      this.held = [];
      await this.readOnce();
    }
  }

  private async readOnce(): Promise<void> {
    const id = this.id();
    if (id === null) return;
    try {
      const [page, waiting] = await Promise.all([this.core.messages(id), this.core.waiting(id)]);
      if (this.id() !== id) {
        this.again = true;
        return;
      }
      const before = this.saved();
      const first = before.findIndex((message) => message.id === page.items[0]?.id);
      // Without a message in common, there could be a gap.
      if (first < 0) this.older.set(page.next_cursor);
      this.saved.set([...before.slice(0, Math.max(first, 0)), ...page.items]);
      this.waiting.set(waiting);
      this.live.set(page.live);
      this.refusal.set(page.refusal);
      this.loaded.set(true);
      this.unread.set(null);
      for (const update of this.held.splice(0)) this.write(update);
    } catch (error) {
      if (this.id() === id) this.unread.set(explain(error));
    }
  }

  private receive(update: ChatUpdate): void {
    switch (update.type) {
      case 'reset':
        void this.read();
        break;
      case 'changed':
        if (update.instance_id !== this.id()) return;
        this.retrying.set(null);
        void this.read();
        break;
      case 'queue_changed':
        if (update.instance_id === this.id()) void this.read();
        break;
      case 'retrying':
        if (update.instance_id === this.id()) this.retrying.set(update);
        break;
      case 'part_started':
      case 'part_delta':
        if (this.reading) this.held.push(update);
        else this.write(update);
        break;
    }
  }

  /** Adds to the reply only what comes next. */
  private write(update: PartUpdate): void {
    const live = this.live();
    if (live?.message_id !== update.message_id) return;
    const { parts, next_fragment } = live;
    if (update.type === 'part_started') {
      if (update.position < parts.length) return;
      if (update.position > parts.length) return void this.read();
      this.live.set({ ...live, parts: [...parts, { kind: update.kind, text: '', source: null }] });
      return;
    }
    if (update.fragment < next_fragment) return;
    const part = parts.at(update.position);
    if (update.fragment > next_fragment || !part) return void this.read();
    const grown = [...parts];
    grown[update.position] = { ...part, text: part.text + update.text };
    this.live.set({ ...live, parts: grown, next_fragment: next_fragment + 1 });
  }
}
