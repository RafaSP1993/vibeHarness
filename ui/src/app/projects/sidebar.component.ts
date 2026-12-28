import {
  Component,
  DestroyRef,
  ElementRef,
  Injector,
  afterNextRender,
  computed,
  effect,
  inject,
  input,
  output,
  signal,
  untracked,
} from '@angular/core';
import { ConversationListComponent } from '../chat/conversation-list/conversation-list.component';
import { CoreService } from '../core/core.service';
import { Problem, explain } from '../core/errors';
import { newId } from '../core/ids';
import type { Conversation } from '../generated/Conversation';
import type { FoundConversation } from '../generated/FoundConversation';
import { NameEditorComponent } from '../shared/name-editor.component';
import { ProblemComponent } from '../shared/problem.component';
import { Workspace } from './workspace';

/** The time without writing before a search. */
const PAUSE = 200;

/** The project, its conversations and the search. */
@Component({
  selector: 'app-sidebar',
  imports: [ConversationListComponent, NameEditorComponent, ProblemComponent],
  templateUrl: './sidebar.component.html',
  styleUrl: './sidebar.component.scss',
})
export class SidebarComponent {
  private readonly core = inject(CoreService);
  private readonly injector = inject(Injector);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  protected readonly workspace = inject(Workspace);

  readonly selected = input.required<string | null>();
  /** `null` for a new one. */
  readonly chosen = output<Conversation | null>();
  readonly projectChosen = output<string>();
  readonly projectDeleted = output<string>();
  readonly conversationDeleted = output<string>();
  readonly instructionsAsked = output();

  protected readonly problem = signal<Problem | null>(null);
  protected readonly options = signal(false);
  protected readonly naming = signal<'new' | 'rename' | null>(null);
  protected readonly words = signal('');
  protected readonly found = signal<FoundConversation[] | null>(null);
  /** Without the ones whose first message was refused. */
  protected readonly started = computed(() =>
    this.workspace.conversations().filter((one) => one.title || one.id === this.selected()),
  );

  private timer: ReturnType<typeof setTimeout> | undefined;
  private search = 0;
  /** Trying again must not create two projects. */
  private newProject = '';

  constructor() {
    inject(DestroyRef).onDestroy(() => clearTimeout(this.timer));
    // Also a notification changes the project.
    effect(() => {
      this.workspace.id();
      untracked(() => this.look(''));
    });
  }

  protected chooseProject(id: string): void {
    this.naming.set(null);
    this.options.set(false);
    this.projectChosen.emit(id);
  }

  protected look(words: string): void {
    this.words.set(words);
    this.search++;
    clearTimeout(this.timer);
    if (!words.trim()) this.found.set(null);
    else this.timer = setTimeout(() => void this.find(this.search), PAUSE);
  }

  protected name(what: 'new' | 'rename'): void {
    this.newProject = newId();
    this.naming.set(what);
  }

  protected closeNaming(): void {
    this.naming.set(null);
    this.options.set(false);
    this.focus('#project-options');
  }

  protected askInstructions(): void {
    this.options.set(false);
    this.instructionsAsked.emit();
  }

  protected readonly saveName = (name: string): Promise<boolean> =>
    this.attempt(async () => {
      const project = this.workspace.current();
      if (this.naming() === 'rename') {
        if (project) await this.workspace.renameProject(project, name);
        return;
      }
      const created = await this.core.createProject(this.newProject, name);
      this.workspace.projects.update((all) => [...all, created]);
      this.chooseProject(created.id);
    });

  protected readonly rename = (one: Conversation, title: string): Promise<boolean> =>
    this.attempt(() => this.workspace.rename(one, title));

  protected async deleteProject(): Promise<void> {
    const project = this.workspace.current();
    if (!project) return;
    await this.attempt(async () => {
      if (!(await this.workspace.deleteProject(project))) return;
      this.options.set(false);
      this.projectDeleted.emit(project.id);
      this.focus('#project');
    });
  }

  protected async delete(one: Conversation): Promise<void> {
    await this.attempt(async () => {
      if (!(await this.workspace.delete(one))) return;
      this.conversationDeleted.emit(one.id);
      this.focus('.new');
    });
  }

  protected async showMore(): Promise<void> {
    await this.attempt(() => this.workspace.showMore());
  }

  private async find(search: number): Promise<void> {
    await this.attempt(async () => {
      const found = await this.core.search(this.workspace.id(), this.words());
      // The user went on writing.
      if (this.search === search) this.found.set(found);
    });
  }

  /** What had the focus went away. */
  private focus(selector: string): void {
    const read = () => this.host.nativeElement.querySelector<HTMLElement>(selector)?.focus();
    afterNextRender({ read }, { injector: this.injector });
  }

  private async attempt(work: () => Promise<void>): Promise<boolean> {
    try {
      await work();
      this.problem.set(null);
      return true;
    } catch (error) {
      this.problem.set(explain(error));
      // The next attempt needs the version of now.
      if ((error as { code?: string }).code === 'version_conflict') {
        await this.workspace.read(true).catch(() => undefined);
      }
      return false;
    }
  }
}
