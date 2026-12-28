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
import { InstructionsComponent } from '../projects/instructions.component';
import { SidebarComponent } from '../projects/sidebar.component';
import { Workspace } from '../projects/workspace';
import { ProblemComponent } from '../shared/problem.component';
import { StatusComponent } from '../status/status.component';
import { ComposerComponent } from './composer/composer.component';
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
    InstructionsComponent,
    ProblemComponent,
    SidebarComponent,
    StatusComponent,
    TurnComponent,
  ],
  providers: [OpenConversation, Workspace],
  templateUrl: './chat.component.html',
  styleUrl: './chat.component.scss',
})
export class ChatComponent {
  private readonly core = inject(CoreService);
  private readonly injector = inject(Injector);
  protected readonly open = inject(OpenConversation);
  protected readonly workspace = inject(Workspace);

  protected readonly models = signal<ModelChoice[]>([]);
  protected readonly model = signal('');
  /** The screen of the instructions is open. */
  protected readonly instructing = signal(false);
  /** It can be outside the part of the list that was read. */
  private readonly opened = signal<Conversation | null>(null);
  /** The open conversation of each project. */
  private readonly left = new Map<string, Conversation | null>();
  protected readonly spending = signal<TodaySpending | null>(null);
  private readonly refused = signal<Problem | null>(null);
  private readonly unread = signal<Problem | null>(null);
  protected readonly problem = computed(() => this.refused() ?? this.unread());
  /** Only the end of a reply is read aloud, not each word. */
  protected readonly announced = signal('');

  protected readonly current = computed(() => {
    const id = this.open.id();
    const opened = this.opened();
    const listed = this.workspace.conversations().find((one) => one.id === id);
    return listed ?? (opened?.id === id ? opened : null);
  });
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
  /** Some updates were lost, so the whole list has to be read. */
  private lost = false;

  constructor() {
    const stop = inject(UpdatesService).listen((update) => {
      if (update.type === 'reset') this.lost = true;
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
    if (!this.models().length || !this.workspace.id()) await this.refresh();
    return this.open.send(text, this.workspace.id(), this.model());
  };

  protected choose(one: Conversation | null): void {
    this.show(one);
    this.composer().focus();
  }

  /** The focus stays in the list of projects: the arrows of the keyboard change it. */
  protected async chooseProject(id: string): Promise<void> {
    this.left.set(this.workspace.id(), this.current());
    this.workspace.choose(id);
    this.show(this.left.get(id) ?? null);
    await this.refresh();
  }

  protected async projectDeleted(id: string): Promise<void> {
    this.left.delete(id);
    await this.refresh();
    this.show(this.left.get(this.workspace.id()) ?? null);
  }

  protected conversationDeleted(id: string): void {
    if (this.open.id() === id) this.show(null);
  }

  private show(one: Conversation | null): void {
    this.atEnd = true;
    this.instructing.set(false);
    this.announced.set('');
    this.opened.set(one);
    void this.open.open(one?.id ?? null);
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
        const all = this.lost;
        const [spending] = await Promise.all([this.core.spendingToday(), this.workspace.read(all)]);
        if (all) this.lost = false;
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
