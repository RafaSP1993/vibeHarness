import { Component, inject, signal } from '@angular/core';
import { CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import type { SpendingLimits } from '../../generated/SpendingLimits';
import { ProblemComponent } from '../../shared/problem.component';
import { toDollars, toMicros } from './money';

@Component({
  selector: 'app-limits',
  imports: [ProblemComponent],
  templateUrl: './limits.component.html',
})
export class LimitsComponent {
  private readonly core = inject(CoreService);

  protected readonly limits = signal<SpendingLimits | null>(null);
  protected readonly problem = signal<Problem | null>(null);
  protected readonly mistake = signal(false);
  protected readonly saved = signal(false);
  protected readonly toDollars = toDollars;

  constructor() {
    this.core.budgets().then(
      (limits) => this.limits.set(limits),
      (error: unknown) => this.problem.set(explain(error)),
    );
  }

  protected async save(event: Event, turn: string, calls: string, day: string): Promise<void> {
    event.preventDefault();
    this.problem.set(null);
    this.saved.set(false);
    const turn_cost = toMicros(turn);
    const day_cost = toMicros(day);
    const wrong = turn_cost === null || day_cost === null || !/^\d{1,5}$/.test(calls.trim());
    this.mistake.set(wrong);
    if (wrong) return;
    try {
      await this.core.saveBudgets({ turn_cost, turn_calls: Number(calls), day_cost });
      this.saved.set(true);
    } catch (error) {
      this.problem.set(explain(error));
    }
  }
}
