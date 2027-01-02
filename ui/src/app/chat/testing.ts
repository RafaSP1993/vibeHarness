import type { CoreService } from '../core/core.service';
import type { ChatUpdate } from '../generated/ChatUpdate';
import type { Message } from '../generated/Message';
import type { MessagePage } from '../generated/MessagePage';
import type { ModelChoice } from '../generated/ModelChoice';
import type { TurnStatus } from '../generated/TurnStatus';
import type { WaitingMessage } from '../generated/WaitingMessage';

export function question(turn: string, text: string, status: TurnStatus = 'completed'): Message {
  return {
    id: `${turn}-question`,
    turn_id: turn,
    turn_status: status,
    author: 'user',
    complete: true,
    parts: [{ kind: 'text', text, source: null }],
    call: null,
  };
}

export function reply(turn: string, text: string, status: TurnStatus = 'completed'): Message {
  return {
    ...question(turn, text, status),
    id: `${turn}-reply`,
    author: 'model',
    complete: status === 'completed',
    parts: text ? [{ kind: 'text', text, source: null }] : [],
    call: {
      model: 'Large 4',
      instead_of: null,
      status,
      end: status === 'completed' ? 'completed' : null,
      error: null,
      input_tokens: 10,
      output_tokens: 5,
      cost: 100,
      cost_is_maximum: false,
      duration_ms: 1000,
      instructions: null,
    },
  };
}

export function model(id: string, name: string, more: Partial<ModelChoice> = {}): ModelChoice {
  const prices = { input_price: 1_000_000, output_price: 3_000_000 };
  return { id, name, provider: 'mistral', ...prices, state: 'ready', ...more };
}

export function waiting(id: string, more: Partial<WaitingMessage> = {}): WaitingMessage {
  const text = `Text of ${id}`;
  return { id, text, quotes: [], model_id: null, held: false, version: 1, ...more };
}

export function page(items: Message[], more: Partial<MessagePage> = {}): MessagePage {
  return { items, next_cursor: null, live: null, refusal: null, ...more };
}

/** A core with one conversation, `chat`, that the test controls. */
export class FakeCore {
  update: (update: ChatUpdate) => void = () => undefined;
  page = page([]);
  spent = { used: 120_000, limit: null as number | null };

  readonly openUpdates = vi.fn((received: (update: ChatUpdate) => void) => {
    this.update = received;
    return Promise.resolve();
  });
  readonly watch = vi.fn(() => Promise.resolve());
  readonly confirmRead = vi.fn(() => Promise.resolve());
  readonly messages = vi.fn<CoreService['messages']>(() => Promise.resolve(this.page));
  queue: WaitingMessage[] = [];
  readonly waiting = vi.fn<CoreService['waiting']>(() => Promise.resolve(this.queue));
  readonly editWaiting = vi.fn(() => Promise.resolve());
  readonly removeWaiting = vi.fn(() => Promise.resolve());
  readonly sendNow = vi.fn(() => Promise.resolve());
  readonly sendMessage = vi.fn<CoreService['sendMessage']>(() => Promise.resolve('t'));
  readonly stopTurn = vi.fn(() => Promise.resolve());
  readonly retryTurn = vi.fn<CoreService['retryTurn']>(() => Promise.resolve());
  readonly openProtected = vi.fn(() => Promise.resolve());
  readonly models = vi.fn<CoreService['models']>(() =>
    Promise.resolve([model('large', 'Large 4'), model('small', 'Small 4')]),
  );
  readonly projects = vi.fn(() => Promise.resolve([{ id: 'home', name: 'Personal', version: 1 }]));
  readonly conversation = {
    id: 'chat',
    project_id: 'home',
    model_id: 'large',
    title: 'Hola',
    version: 1,
    running: false,
  };
  readonly conversations = vi.fn<CoreService['conversations']>(() =>
    Promise.resolve({ items: [this.conversation], next_cursor: null }),
  );
  readonly createConversation = vi.fn<CoreService['createConversation']>(() =>
    Promise.resolve(this.conversation),
  );
  readonly createProject = vi.fn((id: string, name: string) =>
    Promise.resolve({ id, name, version: 1 }),
  );
  readonly renameProject = vi.fn((id: string, version: number, name: string) =>
    Promise.resolve({ id, name, version: version + 1 }),
  );
  readonly deleteProject = vi.fn(() => Promise.resolve(true));
  readonly renameConversation = vi.fn((id: string, version: number, title: string) =>
    Promise.resolve({ ...this.conversation, id, title, version: version + 1 }),
  );
  readonly deleteConversation = vi.fn(() => Promise.resolve(true));
  readonly search = vi.fn<CoreService['search']>(() => Promise.resolve([]));
  readonly instructions = vi.fn(() => Promise.resolve({ version: 1, body: 'Be brief', at: 0 }));
  readonly saveInstructions = vi.fn((_: string, version: number, body: string) =>
    Promise.resolve({ version: version + 1, body, at: 0 }),
  );
  readonly instructionsHistory = vi.fn<CoreService['instructionsHistory']>(() =>
    Promise.resolve([]),
  );
  readonly stats = vi.fn<CoreService['stats']>(() => Promise.resolve({ models: [], days: [] }));
  readonly spendingToday = vi.fn(() => Promise.resolve(this.spent));
  readonly backupsNotice = vi.fn<CoreService['backupsNotice']>(() => Promise.resolve(null));
  readonly appStatus = vi.fn(() =>
    Promise.resolve({
      app_version: '1',
      sqlite_version: '1',
      starts: 1,
      audit_intact: true,
      demo: false,
    }),
  );

  readonly delta = (fragment: number, text: string, position = 0) =>
    this.update({ type: 'part_delta', message_id: 't-reply', position, fragment, text });
  readonly part = (position: number) =>
    this.update({ type: 'part_started', message_id: 't-reply', position, kind: 'text' });
  readonly changed = (running = true) =>
    this.update({ type: 'changed', instance_id: 'chat', running });

  /** A reply until now, with its next fragment. */
  writing(text: string, next: number): void {
    const parts = [{ kind: 'text' as const, text, source: null }];
    const live = { message_id: 't-reply', parts, next_fragment: next };
    // What is saved is behind.
    this.page = page([question('t', 'Hola', 'running'), reply('t', '', 'running')], { live });
  }
}

export const settle = () => new Promise((done) => setTimeout(done));
