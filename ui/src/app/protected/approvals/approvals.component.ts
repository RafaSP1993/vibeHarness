import { Component, DestroyRef, computed, inject, signal } from '@angular/core';
import { Choice, CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import type { PendingApproval } from '../../generated/PendingApproval';
import { ProblemComponent } from '../../shared/problem.component';
import { RevealComponent } from './reveal';

const REFRESH_MS = 2000;
/** The buttons wait this long after a change, so that a click cannot land on a new request. */
const LOCK_MS = 1000;
const LAST_DATE = 8.64e15;
const DATE = new Intl.DateTimeFormat('es-ES', { dateStyle: 'long', timeStyle: 'short' });

@Component({
  selector: 'app-approvals',
  imports: [ProblemComponent, RevealComponent],
  templateUrl: './approvals.component.html',
  styleUrl: './approvals.component.scss',
  host: { '(window:focus)': 'returned()' },
})
export class ApprovalsComponent {
  private readonly core = inject(CoreService);
  private asked = 0;
  private unlock?: ReturnType<typeof setTimeout>;

  protected readonly pending = signal<PendingApproval[] | null>(null);
  /** One at a time, from the oldest. */
  protected readonly shown = computed(() => (this.pending() ?? []).slice(0, 1));
  protected readonly locked = signal(true);
  protected readonly unreadable = signal<Problem | null>(null);
  protected readonly refused = signal<Problem | null>(null);

  constructor() {
    void this.refresh();
    const timer = setInterval(() => void this.refresh(), REFRESH_MS);
    inject(DestroyRef).onDestroy(() => {
      clearInterval(timer);
      clearTimeout(this.unlock);
    });
  }

  /** The main window can bring this one to the front while the user types. */
  protected returned(): void {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    this.lock();
  }

  protected date(time: number): { iso: string; text: string } {
    const date = new Date(Math.min(time, LAST_DATE));
    return { iso: date.toISOString(), text: DATE.format(date) };
  }

  protected async decide(approval: PendingApproval, choice: Choice): Promise<void> {
    if (this.locked()) return;
    clearTimeout(this.unlock);
    this.locked.set(true);
    this.refused.set(null);
    try {
      await this.core.decide(approval.id, approval.action_hash, choice);
    } catch (error) {
      this.refused.set(explain(error));
    }
    await this.refresh();
    this.lock();
  }

  private async refresh(): Promise<void> {
    const turn = ++this.asked;
    try {
      const now = await this.core.approvals();
      if (turn !== this.asked) return;
      const before = this.pending()?.map((approval) => approval.id);
      this.pending.set(now);
      this.unreadable.set(null);
      if (String(before) !== String(now.map((approval) => approval.id))) this.lock();
    } catch (error) {
      if (turn !== this.asked) return;
      this.pending.set(null);
      this.unreadable.set(explain(error));
    }
  }

  private lock(): void {
    clearTimeout(this.unlock);
    this.locked.set(true);
    this.unlock = setTimeout(() => this.locked.set(false), LOCK_MS);
  }
}
