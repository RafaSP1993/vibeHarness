import { Component, computed, inject, input, signal } from '@angular/core';
import { CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import { ProblemComponent } from '../problem.component';
import { GrowingText } from './growing-text';
import { PiecesComponent } from './pieces.component';

/** Shows the Markdown that a model writes, without ever creating HTML from it. */
@Component({
  selector: 'app-safe-text',
  imports: [PiecesComponent, ProblemComponent],
  template: `
    @if (problem(); as problem) {
      <app-problem [problem]="problem" />
    }
    @for (block of blocks(); track $index) {
      <app-pieces [pieces]="block" (opened)="open($event)" />
    }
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
  private known = '';
  private growing = new GrowingText();
  protected readonly blocks = computed(() => {
    const text = this.text();
    if (!text.startsWith(this.known)) {
      this.known = '';
      this.growing = new GrowingText();
    }
    const more = text.slice(this.known.length);
    this.known = text;
    return this.growing.append(more);
  });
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
