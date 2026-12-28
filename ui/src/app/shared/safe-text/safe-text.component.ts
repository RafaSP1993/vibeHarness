import { Component, computed, inject, input, signal } from '@angular/core';
import { CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import { ProblemComponent } from '../problem.component';
import { toPieces } from './pieces';
import { PiecesComponent } from './pieces.component';

/** Shows the Markdown that a model writes, without ever creating HTML from it. */
@Component({
  selector: 'app-safe-text',
  imports: [PiecesComponent, ProblemComponent],
  template: `
    @if (problem(); as problem) {
      <app-problem [problem]="problem" />
    }
    <app-pieces [pieces]="pieces()" (opened)="open($event)" />
  `,
  styles: `
    :host {
      display: block;
      white-space: pre-wrap;
      overflow-wrap: anywhere;
    }
  `,
})
export class SafeTextComponent {
  private readonly core = inject(CoreService);
  readonly text = input.required<string>();
  protected readonly pieces = computed(() => toPieces(this.text()));
  protected readonly problem = signal<Problem | null>(null);

  /** The core shows the whole address and asks before it opens the browser. */
  protected async open(url: string): Promise<void> {
    this.problem.set(null);
    try {
      await this.core.openLink(url);
    } catch (error) {
      this.problem.set(explain(error));
    }
  }
}
