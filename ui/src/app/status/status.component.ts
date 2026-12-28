import { Component, inject, signal } from '@angular/core';
import { CoreService } from '../core/core.service';
import { Problem, explain } from '../core/errors';
import type { AppStatus } from '../generated/AppStatus';
import type { Section } from '../generated/Section';
import { ProblemComponent } from '../shared/problem.component';

@Component({
  selector: 'app-status',
  imports: [ProblemComponent],
  templateUrl: './status.component.html',
})
export class StatusComponent {
  private readonly core = inject(CoreService);

  protected readonly status = signal<AppStatus | null>(null);
  protected readonly problem = signal<Problem | null>(null);
  protected readonly notOpened = signal<Problem | null>(null);
  protected readonly sections: { section: Section; name: string }[] = [
    { section: 'approvals', name: 'Acciones por aprobar' },
    { section: 'keys', name: 'Claves' },
    { section: 'domains', name: 'Sitios permitidos' },
    { section: 'limits', name: 'Límites de gasto' },
  ];

  constructor() {
    void this.load();
  }

  protected async open(section: Section): Promise<void> {
    this.notOpened.set(null);
    try {
      await this.core.openProtected(section);
    } catch (error) {
      this.notOpened.set(explain(error));
    }
  }

  private async load(): Promise<void> {
    try {
      this.status.set(await this.core.appStatus());
    } catch (error) {
      this.problem.set(explain(error));
    }
  }
}
