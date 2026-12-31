import { Component, DestroyRef, inject, signal } from '@angular/core';
import { CoreService } from '../core/core.service';
import { Problem, explain } from '../core/errors';
import type { AppStatus } from '../generated/AppStatus';
import type { BackupsNotice } from '../generated/BackupsNotice';
import type { Section } from '../generated/Section';
import { ProblemComponent } from '../shared/problem.component';

const HOUR = 3_600_000;

@Component({
  selector: 'app-status',
  imports: [ProblemComponent],
  templateUrl: './status.component.html',
})
export class StatusComponent {
  private readonly core = inject(CoreService);

  protected readonly status = signal<AppStatus | null>(null);
  protected readonly notice = signal<BackupsNotice | null>(null);
  protected readonly problem = signal<Problem | null>(null);
  protected readonly notOpened = signal<Problem | null>(null);
  protected readonly sections: { section: Section; name: string }[] = [
    { section: 'approvals', name: 'Acciones por aprobar' },
    { section: 'keys', name: 'Claves' },
    { section: 'providers', name: 'Proveedores' },
    { section: 'domains', name: 'Sitios permitidos' },
    { section: 'limits', name: 'Límites de gasto' },
    { section: 'backups', name: 'Copias y borrado' },
  ];

  constructor() {
    void this.load();
    // The user comes back from the protected window, or after some time.
    const check = () => void this.check();
    window.addEventListener('focus', check);
    const timer = setInterval(check, HOUR);
    inject(DestroyRef).onDestroy(() => {
      window.removeEventListener('focus', check);
      clearInterval(timer);
    });
    check();
  }

  protected async open(section: Section): Promise<void> {
    this.notOpened.set(null);
    try {
      await this.core.openProtected(section);
    } catch (error) {
      this.notOpened.set(explain(error));
    }
  }

  private async check(): Promise<void> {
    // The status already says if the core does not work.
    this.notice.set(await this.core.backupsNotice().catch(() => null));
  }

  private async load(): Promise<void> {
    try {
      this.status.set(await this.core.appStatus());
    } catch (error) {
      this.problem.set(explain(error));
    }
  }
}
