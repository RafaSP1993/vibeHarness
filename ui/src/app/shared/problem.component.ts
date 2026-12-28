import { Component, input } from '@angular/core';
import type { Problem } from '../core/errors';

@Component({
  selector: 'app-problem',
  template: `
    <div class="alert alert-danger" role="alert">
      <p>{{ problem().explanation }}</p>
      <code class="text-break">{{ problem().detail }}</code>
    </div>
  `,
})
export class ProblemComponent {
  readonly problem = input.required<Problem>();
}
