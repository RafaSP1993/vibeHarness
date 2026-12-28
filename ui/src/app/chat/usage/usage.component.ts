import { Component, computed, input } from '@angular/core';
import type { CallInfo } from '../../generated/CallInfo';
import { duration, money, tokens } from '../words';

/** What a reply used: tokens, cost and time. */
@Component({
  selector: 'app-usage',
  template: `<p [title]="detail()">{{ text() }}</p>`,
  styles: `
    p {
      margin: 0;
      color: var(--bs-secondary-color);
      font-size: 0.8125rem;
      font-variant-numeric: tabular-nums;
    }
  `,
})
export class UsageComponent {
  readonly call = input.required<CallInfo>();

  protected readonly text = computed(() => {
    const { input_tokens, output_tokens, cost, cost_is_maximum, duration_ms } = this.call();
    const known = input_tokens !== null && output_tokens !== null;
    const parts = [
      known ? tokens(input_tokens + output_tokens) : 'tokens sin datos',
      cost_is_maximum ? `como máximo ${money(cost)}` : money(cost),
    ];
    if (duration_ms !== null) parts.push(duration(duration_ms));
    return parts.join(', ');
  });
  protected readonly detail = computed(() => {
    const { input_tokens, output_tokens } = this.call();
    const count = (value: number | null) => (value === null ? 'sin datos' : tokens(value));
    return `Enviado: ${count(input_tokens)}. Recibido: ${count(output_tokens)}.`;
  });
}
