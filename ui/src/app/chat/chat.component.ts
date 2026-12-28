import {
  Component,
  DestroyRef,
  ElementRef,
  Injector,
  WritableSignal,
  afterNextRender,
  afterRenderEffect,
  computed,
  effect,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { CoreService } from '../core/core.service';
import { Problem, explain } from '../core/errors';
import { UpdatesService } from '../core/updates.service';
import type { Conversation } from '../generated/Conversation';
import type { ModelChoice } from '../generated/ModelChoice';
import type { Section } from '../generated/Section';
import type { TodaySpending } from '../generated/TodaySpending';
import { ProblemComponent } from '../shared/problem.component';
import { StatusComponent } from '../status/status.component';
import { ComposerComponent } from './composer/composer.component';
import { ConversationListComponent } from './conversation-list/conversation-list.component';
import { OpenConversation } from './open-conversation';
import { TurnComponent } from './turn/turn.component';
import { endingOf, money, waitingFor } from './words';

/** Closer than this to the end, the view follows the text. */
const NEAR = 40;

/** The main window: the conversations and the one that is open. */
@Component({
  selector: 'app-chat',
  imports: [
    ComposerComponent,
    ConversationListComponent,
    ProblemComponent,
    StatusComponent,
    TurnComponent,
  ],
  providers: [OpenConversation],
  templateUrl: './chat.component.html',
  styleUrl: './chat.component.scss',
})
export class ChatComponent {
  private readonly core = inject(CoreService);
  private readonly injector = inject(Injector);
  protected readonly open = inject(OpenConversation);

  protected readonly models = signal<ModelChoice[]>([]);
  protected readonly model = signal('');
  /** Empty until it is read. */
  protected readonly project = signal('');
  protected readonly conversations = signal<Conversation[]>([]);
  protected readonly more = signal<string | null>(null);
  protected readonly spending = signal<TodaySpending | null>(null);
  private readonly refused = signal<Problem | null>(null);
  private readonly unread = signal<Problem | null>(null);
  protected readonly problem = computed(() => this.refused() ?? this.unread());
  /** Only the end of a reply is read aloud, not each word. */
  protected readonly announced = signal('');

  /** Without the ones whose first message was refused. */
  protected readonly started = computed(() =>
    this.conversations().filter((one) => one.title || one.id === this.open.id()),
  );
  protected readonly current = computed(() =>
    this.conversations().find((one) => one.id === this.open.id()),
  );
  protected readonly modelName = computed(() => {
    const id = this.current()?.model_id;
    return this.models().find((model) => model.id === id)?.name ?? '';
  });
  protected readonly waiting = computed(() => {
    const retrying = this.open.retrying();
    return retrying && waitingFor(retrying);
  });
  protected readonly today = computed(() => {
    const spending = this.spending();
    if (!spending) return null;
    const { used, limit } = spending;
    const near = limit !== null && used >= limit * 0.8;
    const text = limit === null ? money(used) : `${money(used)} de ${money(limit)}`;
    return { text, near, reached: limit !== null && used >= limit };
  });

  private readonly view = viewChild.required<ElementRef<HTMLElement>>('view');
  private readonly composer = viewChild.required(ComposerComponent);
  private atEnd = true;
  private refreshing = false;
  private again = false;

  constructor() {
    const stop = inject(UpdatesService).listen((update) => {
      if (['reset', 'changed', 'limit_warning'].includes(update.type)) void this.refresh();
    });
    inject(DestroyRef).onDestroy(stop);
    afterRenderEffect(() => {
      this.open.turns();
      this.waiting();
      if (this.atEnd) this.toEnd();
    });
    let running: string | null = null;
    effect(() => {
      const turn = this.open.turns().at(-1);
      const asked = this.open.asked();
      if (turn?.status === 'running') {
        this.announced.set('');
      } else if (turn && (turn.id === running || turn.id === asked)) {
        // It can end before the first reading.
        this.announced.set(endingOf(turn)?.text ?? 'La respuesta ha terminado.');
        this.open.asked.set(null);
      }
      running = this.open.running();
    });
    void this.start();
  }

  protected readonly send = async (text: string): Promise<string | null> => {
    this.atEnd = true;
    this.refused.set(null);
    // If they could not be read at the start.
    if (!this.models().length || !this.project()) await this.refresh();
    return this.open.send(text, this.project(), this.model());
  };

  protected choose(id: string | null): void {
    this.atEnd = true;
    this.announced.set('');
    this.composer().focus();
    void this.open.open(id);
  }

  protected retry(turnId: string): void {
    void this.open.retry(turnId);
    // The button goes away.
    this.composer().focus();
  }

  protected scrolled(): void {
    const { scrollHeight, scrollTop, clientHeight } = this.view().nativeElement;
    this.atEnd = scrollHeight - scrollTop - clientHeight < NEAR;
  }

  /** Keeps the message that the user is reading in its place. */
  protected async showOlder(): Promise<void> {
    const view = this.view().nativeElement;
    const below = view.scrollHeight - view.scrollTop;
    this.atEnd = false;
    await this.open.showOlder();
    view.focus();
    const back = () => (view.scrollTop = view.scrollHeight - below);
    afterNextRender({ write: back }, { injector: this.injector });
  }

  protected async openProtected(section: Section): Promise<void> {
    await this.attempt(this.refused, () => this.core.openProtected(section));
  }

  protected async showMore(): Promise<void> {
    await this.attempt(this.refused, async () => {
      const page = await this.core.conversations(this.project(), this.more());
      this.conversations.update((all) => join(all, page.items));
      this.more.set(page.next_cursor);
    });
  }

  private toEnd(): void {
    const view = this.view().nativeElement;
    view.scrollTop = view.scrollHeight;
  }

  private async start(): Promise<void> {
    await Promise.all([this.open.open(null), this.refresh()]);
  }

  /** The list and the spending of today. Many changes at once need one more reading, not many. */
  private async refresh(): Promise<void> {
    this.again = true;
    if (this.refreshing) return;
    this.refreshing = true;
    while (this.again) {
      this.again = false;
      await this.attempt(this.unread, async () => {
        if (!this.models().length) await this.loadModels();
        if (!this.project()) this.project.set((await this.core.projects())[0].id);
        const [page, spending] = await Promise.all([
          this.core.conversations(this.project()),
          this.core.spendingToday(),
        ]);
        const known = this.conversations();
        this.conversations.set(join(page.items, known));
        if (known.length <= page.items.length) this.more.set(page.next_cursor);
        this.spending.set(spending);
      });
    }
    this.refreshing = false;
  }

  private async loadModels(): Promise<void> {
    const models = await this.core.models();
    this.models.set(models);
    this.model.set(models.at(0)?.id ?? '');
  }

  private async attempt(
    problem: WritableSignal<Problem | null>,
    work: () => Promise<void>,
  ): Promise<void> {
    try {
      await work();
      problem.set(null);
    } catch (error) {
      problem.set(explain(error));
    }
  }
}

function join(first: Conversation[], second: Conversation[]): Conversation[] {
  const ids = new Set(first.map((one) => one.id));
  return [...first, ...second.filter((one) => !ids.has(one.id))];
}
