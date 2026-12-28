import { Component, inject, signal } from '@angular/core';
import { CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import type { ProjectDomains } from '../../generated/ProjectDomains';
import { ProblemComponent } from '../../shared/problem.component';

@Component({
  selector: 'app-domains',
  imports: [ProblemComponent],
  templateUrl: './domains.component.html',
})
export class DomainsComponent {
  private readonly core = inject(CoreService);

  protected readonly projects = signal<ProjectDomains[]>([]);
  protected readonly problem = signal<Problem | null>(null);
  /** Each change sends the whole list, so the next one waits for the new list. */
  protected readonly busy = signal(false);

  constructor() {
    void this.run(() => Promise.resolve());
  }

  protected add(event: Event, project: ProjectDomains, field: HTMLInputElement): void {
    event.preventDefault();
    void this.run(async () => {
      await this.core.saveDomains(project.project_id, [...project.hosts, field.value.trim()]);
      field.value = '';
    });
  }

  protected remove(project: ProjectDomains, host: string): void {
    const hosts = project.hosts.filter((one) => one !== host);
    void this.run(() => this.core.saveDomains(project.project_id, hosts));
  }

  /** Does the work and shows the lists as the core has them. */
  private async run(work: () => Promise<void>): Promise<void> {
    if (this.busy()) return;
    this.busy.set(true);
    this.problem.set(null);
    try {
      await work();
    } catch (error) {
      this.problem.set(explain(error));
    }
    try {
      this.projects.set(await this.core.domains());
    } catch (error) {
      this.projects.set([]);
      this.problem.set(explain(error));
    }
    this.busy.set(false);
  }
}
