import { Component, OnInit, computed, inject, input, output, signal } from '@angular/core';
import { CoreService } from '../core/core.service';
import { Problem, explain } from '../core/errors';
import type { InstructionsVersion } from '../generated/InstructionsVersion';
import type { ProjectInfo } from '../generated/ProjectInfo';
import { ProblemComponent } from '../shared/problem.component';
import { diff } from './diff';
import { Workspace } from './workspace';

/** In characters. The core has the same limit. */
const LONGEST = 16_000;

const time = new Intl.DateTimeFormat('es', { dateStyle: 'medium', timeStyle: 'short' });
const number = new Intl.NumberFormat('es');

/** What the user wants in every conversation of a project. */
@Component({
  selector: 'app-instructions',
  imports: [ProblemComponent],
  templateUrl: './instructions.component.html',
  styleUrl: './instructions.component.scss',
})
export class InstructionsComponent implements OnInit {
  private readonly core = inject(CoreService);
  private readonly workspace = inject(Workspace);

  readonly project = input.required<ProjectInfo>();
  readonly closed = output();

  protected readonly saved = signal<InstructionsVersion | null>(null);
  protected readonly text = signal('');
  /** What was saved in another place while the user was writing. */
  protected readonly other = signal<InstructionsVersion | null>(null);
  protected readonly history = signal<InstructionsVersion[] | null>(null);
  protected readonly chosen = signal<InstructionsVersion | null>(null);
  protected readonly problem = signal<Problem | null>(null);
  protected readonly saving = signal(false);
  protected readonly done = signal(false);

  protected readonly changed = computed(() => this.text() !== (this.saved()?.body ?? ''));
  private readonly length = computed(() => [...this.text()].length);
  protected readonly over = computed(() => this.length() > LONGEST);
  protected readonly count = computed(() => {
    const over = this.length() - LONGEST;
    if (over > 0) return `${over === 1 ? 'Sobra' : 'Sobran'} ${number.format(over)}`;
    return `${number.format(this.length())} de ${number.format(LONGEST)} caracteres`;
  });
  protected readonly lines = computed(() => {
    const chosen = this.chosen();
    return chosen && diff(chosen.body, this.saved()?.body ?? '');
  });

  async ngOnInit(): Promise<void> {
    await this.attempt(async () => {
      const saved = await this.core.instructions(this.project().id);
      const draft = this.workspace.drafts.get(this.project().id);
      if (draft && draft.version !== saved.version) {
        this.saved.set({ ...saved, version: draft.version });
        this.other.set(saved);
      } else {
        this.saved.set(saved);
      }
      this.text.set(draft?.body ?? saved.body);
    });
  }

  protected write(text: string): void {
    this.done.set(false);
    this.text.set(text);
    this.keep();
  }

  protected async save(body = this.text()): Promise<void> {
    const saved = this.saved();
    const { id } = this.project();
    if (!saved || this.saving()) return;
    this.saving.set(true);
    await this.attempt(async () => {
      try {
        this.accept(await this.core.saveInstructions(id, saved.version, body), body);
      } catch (error) {
        if ((error as { code?: string }).code !== 'version_conflict') throw error;
        this.other.set(await this.core.instructions(id));
      }
      if (this.history()) await this.readHistory();
    });
    this.saving.set(false);
  }

  protected async keepMine(): Promise<void> {
    this.saved.set(this.other());
    this.other.set(null);
    await this.save();
  }

  protected takeOther(other: InstructionsVersion): void {
    this.saved.set(other);
    this.other.set(null);
    this.text.set(other.body);
    this.keep();
  }

  protected async toggleHistory(): Promise<void> {
    this.chosen.set(null);
    if (this.history()) this.history.set(null);
    else await this.attempt(() => this.readHistory());
  }

  protected when(version: InstructionsVersion): string {
    return time.format(version.at);
  }

  private accept(saved: InstructionsVersion, sent: string): void {
    this.saved.set(saved);
    this.chosen.set(null);
    // The user can go on writing while it is saved. An older version takes the place of the text.
    if (this.text() === sent || !this.workspace.drafts.has(this.project().id)) {
      this.text.set(saved.body);
      this.done.set(true);
    }
    this.keep();
  }

  /** What is not saved is still there when the user comes back. */
  private keep(): void {
    const { id } = this.project();
    const version = this.saved()?.version ?? 0;
    if (this.changed()) this.workspace.drafts.set(id, { version, body: this.text() });
    else this.workspace.drafts.delete(id);
  }

  private async readHistory(): Promise<void> {
    const all = await this.core.instructionsHistory(this.project().id);
    this.history.set(all.slice(1));
  }

  private async attempt(work: () => Promise<void>): Promise<void> {
    try {
      await work();
      this.problem.set(null);
    } catch (error) {
      this.problem.set(explain(error));
    }
  }
}
