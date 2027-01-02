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
import type { QuotePlace } from '../generated/QuotePlace';
import type { Section } from '../generated/Section';
import type { TodaySpending } from '../generated/TodaySpending';
import { InstructionsComponent } from '../projects/instructions.component';
import { SidebarComponent } from '../projects/sidebar.component';
import { Workspace } from '../projects/workspace';
import { ProblemComponent } from '../shared/problem.component';
import { LOCAL, providerName } from '../shared/providers';
import { StatsComponent } from '../stats/stats.component';
import { StatusComponent } from '../status/status.component';
import { ComposerComponent } from './composer/composer.component';
import { ModelPickerComponent } from './model-picker/model-picker.component';
import { OpenConversation } from './open-conversation';
import { Quoted, quoteOf } from './quote/quote';
import { TurnComponent } from './turn/turn.component';
import { WaitingComponent } from './waiting/waiting.component';
import { endingOf, money, waitingFor } from './words';

/** Closer than this to the end, the view follows the text. */
const NEAR = 40;

/** The main window: the conversations and the one that is open. */
@Component({
  selector: 'app-chat',
  imports: [
    ComposerComponent,
    InstructionsComponent,
    ModelPickerComponent,
    ProblemComponent,
    SidebarComponent,
    StatsComponent,
    StatusComponent,
    TurnComponent,
    WaitingComponent,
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
  private modelsOf = '';
  /** What the user chose in each conversation, or in a new one. */
  private readonly chosen = signal<Partial<Record<string, string>>>({});
  /** The screen of the instructions is open. */
  protected readonly instructing = signal(false);
  /** The screen of the statistics is open. */
  protected readonly counting = signal(false);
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
  /** Empty if the one of the conversation can no longer be chosen. */
  protected readonly model = computed(() => {
    const id = this.open.id();
    const chosen = this.chosen()[id ?? ''];
    // The projects share the choice for a new conversation, and some cannot use it.
    const usable =
      id !== null || this.models().some((one) => one.id === chosen && one.state === 'ready');
    const model = (usable ? chosen : undefined) ?? (id === null ? null : this.current()?.model_id);
    if (model === null || model === undefined) {
      const ready = this.models().find((one) => one.state === 'ready');
      // Without any, the core says why.
      return (ready ?? this.models().at(0))?.id ?? '';
    }
    return this.models().some((one) => one.id === model) ? model : '';
  });
  /** A provider that has not received anything of this conversation yet. */
  protected readonly newcomer = computed(() => {
    const provider = this.models().find((one) => one.id === this.model())?.provider;
    if (!provider || provider === LOCAL || !this.open.turns().length) return null;
    const names = this.open.turns().map((turn) => turn.reply?.call?.model);
    const before = this.models().some(
      (one) =>
        one.provider === provider &&
        (one.id === this.current()?.model_id || names.includes(one.name)),
    );
    return before ? null : providerName(provider);
  });
  /** What can be quoted of the selected text, and where to offer it. */
  protected readonly selection = signal<{ quoted: Quoted; top: number; left: number } | null>(null);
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
      if (update.type === 'open') void this.bring(update.conversation);
      if (update.type === 'reset') this.lost = true;
      if (['reset', 'changed', 'limit_warning'].includes(update.type)) void this.refresh();
    });
    const select = () => this.select();
    // The user comes back from the protected window.
    const back = () => {
      this.modelsOf = '';
      void this.refresh();
    };
    window.addEventListener('focus', back);
    document.addEventListener('selectionchange', select);
    inject(DestroyRef).onDestroy(() => {
      stop();
      document.removeEventListener('selectionchange', select);
      window.removeEventListener('focus', back);
    });
    afterRenderEffect(() => {
      this.open.turns();
      this.waiting();
      this.open.waiting();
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

  protected readonly send = async (text: string, quotes: QuotePlace[]): Promise<string | null> => {
    this.atEnd = true;
    this.refused.set(null);
    // If they could not be read at the start.
    if (!this.models().length || !this.workspace.id()) await this.refresh();
    const accepted = await this.open.send(text, this.workspace.id(), this.model(), quotes);
    // Perhaps the list was old.
    if (accepted === null) void this.readModels();
    return accepted;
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

  /** From its notification. It can be of another project. */
  private async bring(one: Conversation): Promise<void> {
    if (one.project_id !== this.workspace.id()) {
      this.left.set(this.workspace.id(), this.current());
      this.workspace.choose(one.project_id);
    }
    if (one.id === this.open.id()) this.showMessages();
    else this.show(one);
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
    this.showMessages();
    this.announced.set('');
    this.opened.set(one);
    void this.open.open(one?.id ?? null);
  }

  protected showInstructions(): void {
    this.counting.set(false);
    this.instructing.set(true);
  }

  protected showStats(): void {
    this.instructing.set(false);
    this.counting.set(true);
  }

  private showMessages(): void {
    this.instructing.set(false);
    this.counting.set(false);
  }

  protected chooseModel(id: string): void {
    this.chosen.update((chosen) => ({ ...chosen, [this.open.id() ?? '']: id }));
  }

  protected quote(quoted: Quoted): void {
    document.getSelection()?.removeAllRanges();
    this.selection.set(null);
    this.composer().quote(quoted);
  }

  protected readonly editWaiting = (id: string, version: number, text: string) =>
    this.open.edit(id, version, text);

  protected takeBack(text: string): void {
    this.composer().takeBack(text);
  }

  protected async showSource(messageId: string): Promise<void> {
    this.atEnd = false;
    if (!(await this.open.bring(messageId))) return;
    const write = () => {
      const source = this.view().nativeElement.querySelector<HTMLElement>(
        `[data-message="${CSS.escape(messageId)}"]`,
      );
      if (!source) return;
      source.scrollIntoView({ block: 'center' });
      // Only now: a click on a message must not take the focus.
      source.tabIndex = -1;
      source.addEventListener('blur', () => source.removeAttribute('tabindex'), { once: true });
      source.focus({ preventScroll: true });
    };
    afterNextRender({ write }, { injector: this.injector });
  }

  protected retry(turnId: string): void {
    void this.open.retry(turnId, this.model());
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

  private select(): void {
    const view = this.view().nativeElement;
    const selection = document.getSelection();
    const range = selection?.rangeCount && !selection.isCollapsed ? selection.getRangeAt(0) : null;
    const inside = range && view.contains(range.commonAncestorContainer);
    const quoted = inside && quoteOf(range, (id) => this.open.message(id));
    if (!quoted) return this.selection.set(null);
    const lines = range.getClientRects();
    const last = [...lines].at(-1) ?? view.getBoundingClientRect();
    const frame = view.getBoundingClientRect();
    const left = Math.min(last.right, frame.right - 90) - frame.left;
    this.selection.set({ quoted, top: last.bottom - frame.top + view.scrollTop + 4, left });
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
        const all = this.lost;
        const [spending] = await Promise.all([this.core.spendingToday(), this.workspace.read(all)]);
        if (all) this.lost = false;
        this.spending.set(spending);
        await this.loadModels();
      });
    }
    this.refreshing = false;
  }

  /** They change in the protected window, which says nothing. */
  protected async readModels(): Promise<void> {
    this.modelsOf = '';
    // What is on the screen still works if it cannot.
    await this.loadModels().catch(() => undefined);
  }

  /** Each project can use different ones. */
  private async loadModels(): Promise<void> {
    const project = this.workspace.id();
    if (!project || project === this.modelsOf) return;
    const models = await this.core.models(project);
    if (project !== this.workspace.id()) return;
    this.models.set(models);
    this.modelsOf = project;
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
