import { Component, inject, output, signal } from '@angular/core';
import { CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import type { LocalModel } from '../../generated/LocalModel';
import type { LocalModels } from '../../generated/LocalModels';
import { ProblemComponent } from '../../shared/problem.component';

/** In tokens. Enough to talk, without using much memory. */
const USUAL = 16_384;

const whole = new Intl.NumberFormat('es', { useGrouping: true });

/** The models of Ollama that can be chosen in the conversations. */
@Component({
  selector: 'app-local-models',
  imports: [ProblemComponent],
  templateUrl: './local-models.component.html',
})
export class LocalModelsComponent {
  /** The list of models that can be chosen is another one. */
  readonly changed = output();
  private readonly core = inject(CoreService);

  protected readonly found = signal<LocalModels | null>(null);
  protected readonly problem = signal<Problem | null>(null);
  protected readonly done = signal('');
  protected readonly busy = signal(false);

  constructor() {
    this.look();
  }

  protected look(): void {
    void this.run();
  }

  protected save(model: LocalModel, context: number): void {
    void this.run(async () => {
      await this.core.saveLocalModel(model.name, context);
      this.done.set(`Ya puedes elegir ${model.name} en los proyectos que permiten Ollama.`);
      this.changed.emit();
    });
  }

  protected remove(id: string, name: string): void {
    void this.run(async () => {
      await this.core.removeLocalModel(id);
      this.done.set(`${name} ya no aparece en la app. Ollama lo conserva.`);
      this.changed.emit();
    });
  }

  /** The one that is marked at the start. */
  protected chosen({ context, contexts }: LocalModel): number {
    if (context !== null && contexts.includes(context)) return context;
    return contexts.includes(USUAL) ? USUAL : contexts[0];
  }

  protected tokens(context: number): string {
    return `${whole.format(context)} tokens${context === USUAL ? ' (recomendado)' : ''}`;
  }

  /** Does something, and then looks at what there is. */
  private async run(work?: () => Promise<void>): Promise<void> {
    if (this.busy()) return;
    this.busy.set(true);
    this.problem.set(null);
    this.done.set('');
    try {
      await work?.();
      this.found.set(await this.core.localModels());
    } catch (error) {
      this.problem.set(explain(error));
    }
    this.busy.set(false);
  }
}
