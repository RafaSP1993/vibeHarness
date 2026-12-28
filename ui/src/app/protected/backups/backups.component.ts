import { Component, DestroyRef, computed, inject, signal } from '@angular/core';
import { CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import type { BackupCopy } from '../../generated/BackupCopy';
import type { BackupKind } from '../../generated/BackupKind';
import type { BackupsState } from '../../generated/BackupsState';
import { ProblemComponent } from '../../shared/problem.component';

/** How long the recovery key is on the screen. */
const SHOWN = 60_000;

const KINDS: Record<BackupKind, string> = {
  daily: 'Diaria',
  manual: 'Hecha por ti',
  before_update: 'Antes de actualizar',
  before_restore: 'Antes de restaurar',
};
const time = new Intl.DateTimeFormat('es', { dateStyle: 'medium', timeStyle: 'short' });
const number = new Intl.NumberFormat('es', { maximumFractionDigits: 1 });

/** The copies, their key, and how long the conversations are kept. */
@Component({
  selector: 'app-backups',
  imports: [ProblemComponent],
  templateUrl: './backups.component.html',
})
export class BackupsComponent {
  private readonly core = inject(CoreService);

  protected readonly state = signal<BackupsState | null>(null);
  private readonly refused = signal<Problem | null>(null);
  protected readonly problem = computed(() => {
    const code = this.state()?.problem;
    return this.refused() ?? (code ? explain({ code, message: code, retryable: true }) : null);
  });
  protected readonly done = signal('');
  protected readonly working = signal(false);
  /** The copy that needs the recovery key. */
  protected readonly locked = signal<string | null>(null);
  protected readonly key = signal<string | null>(null);
  /** `undefined` until it is read. */
  protected readonly days = signal<number | null | undefined>(undefined);
  protected readonly chosen = signal<number | null | undefined>(undefined);
  /** The conversations that the chosen time deletes, if they are known. */
  protected readonly deleted = signal<number | null>(0);
  protected readonly times: { days: number; name: string }[] = [
    { days: 30, name: '30 días sin usarlas' },
    { days: 90, name: '90 días sin usarlas' },
    { days: 180, name: '180 días sin usarlas' },
    { days: 365, name: 'Un año sin usarlas' },
  ];
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    inject(DestroyRef).onDestroy(() => this.hideKey());
    void this.attempt(() => this.read());
    void this.attempt(async () => {
      const days = await this.core.retention();
      this.days.set(days);
      this.chosen.set(days);
    });
  }

  protected kind(copy: BackupCopy): string {
    return KINDS[copy.kind];
  }

  protected when(copy: BackupCopy): string {
    return time.format(copy.at);
  }

  protected size({ size }: BackupCopy): string {
    if (size < 1_000_000) return `${number.format(Math.ceil(size / 1000))} KB`;
    return `${number.format(size / 1_000_000)} MB`;
  }

  protected async copyNow(): Promise<void> {
    await this.change(async () => {
      await this.core.createBackup();
      this.done.set('Copia hecha.');
    });
  }

  protected async pickFolder(): Promise<void> {
    await this.change(() => this.core.pickBackupsFolder());
  }

  /** If the user accepts the question of the core, the app starts again. */
  protected async restore(name: string, recovery: string | null): Promise<void> {
    if (recovery === null) this.locked.set(null);
    await this.change(async () => {
      try {
        await this.core.restoreBackup(name, recovery?.trim() ?? null);
      } catch (error) {
        if ((error as { code?: string }).code === 'backup_needs_recovery') this.locked.set(name);
        throw error;
      }
    });
  }

  protected async showKey(): Promise<void> {
    await this.attempt(async () => {
      const key = await this.core.recoveryKey();
      this.hideKey();
      this.key.set(key);
      this.timer = setTimeout(() => this.hideKey(), SHOWN);
    });
  }

  protected hideKey(): void {
    clearTimeout(this.timer);
    this.key.set(null);
  }

  protected async keySaved(): Promise<void> {
    await this.change(async () => {
      await this.core.recoveryKeySaved();
      this.hideKey();
    });
  }

  protected async choose(value: string): Promise<void> {
    const days = value === '' ? null : Number(value);
    const now = this.days() ?? Infinity;
    this.chosen.set(days);
    this.done.set('');
    if (days === null || days >= now) return this.deleted.set(0);
    this.deleted.set(null);
    await this.attempt(async () => {
      const count = await this.core.previewRetention(days);
      // The user can have chosen another one.
      if (this.chosen() === days) this.deleted.set(count);
    });
  }

  protected async saveDays(): Promise<void> {
    const days = this.chosen();
    if (days === undefined) return;
    await this.change(async () => {
      await this.core.saveRetention(days);
      this.days.set(days);
      this.deleted.set(0);
      this.done.set('Guardado.');
    });
  }

  private async read(): Promise<void> {
    this.state.set(await this.core.backups());
  }

  private async change(work: () => Promise<void>): Promise<void> {
    if (this.working()) return;
    this.working.set(true);
    this.done.set('');
    await this.attempt(async () => {
      await work();
      await this.read();
    });
    this.working.set(false);
  }

  private async attempt(work: () => Promise<void>): Promise<void> {
    this.refused.set(null);
    try {
      await work();
    } catch (error) {
      this.refused.set(explain(error));
    }
  }
}
