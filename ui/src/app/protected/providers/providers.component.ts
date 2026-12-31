import { Component, inject, signal } from '@angular/core';
import { CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import type { AllowedInProject } from '../../generated/AllowedInProject';
import type { FallbackChoice } from '../../generated/FallbackChoice';
import { ProblemComponent } from '../../shared/problem.component';
import { PROVIDERS, providerName } from '../../shared/providers';
import { LocalModelsComponent } from '../local-models/local-models.component';

/** What the user has marked in a project, saved or not. */
interface Project {
  name: string;
  saved: AllowedInProject;
  allowed: string[];
  fallback: string;
}

/** Where the messages of each project can go. */
@Component({
  selector: 'app-providers',
  imports: [LocalModelsComponent, ProblemComponent],
  templateUrl: './providers.component.html',
})
export class ProvidersComponent {
  private readonly core = inject(CoreService);

  protected readonly all = PROVIDERS;
  protected readonly providerName = providerName;
  protected readonly projects = signal<Project[]>([]);
  /** The ones of new projects. */
  protected readonly start = signal<string[] | null>(null);
  protected readonly problem = signal<Problem | null>(null);
  protected readonly done = signal('');
  protected readonly busy = signal(false);

  constructor() {
    void this.run(async () => {
      this.start.set(await this.core.defaultProviders());
      const projects = await this.core.domains();
      const read = projects.map(async ({ project_id, name }) =>
        shown(name, await this.core.projectProviders(project_id)),
      );
      this.projects.set(await Promise.all(read));
    });
  }

  protected mark(project: Project, provider: string, marked: boolean): void {
    const allowed = change(project.allowed, provider, marked);
    const kept = choices(project.saved.models, allowed).some((one) => one.id === project.fallback);
    this.replace({ ...project, allowed, fallback: kept ? project.fallback : '' });
  }

  protected choose(project: Project, fallback: string): void {
    this.replace({ ...project, fallback });
  }

  protected markStart(provider: string, marked: boolean): void {
    this.start.update((allowed) => allowed && change(allowed, provider, marked));
  }

  protected save({ name, saved, allowed, fallback }: Project): Promise<void> {
    const { project_id: id, version } = saved;
    return this.run(async () => {
      try {
        const now = await this.core.saveProjectProviders(id, version, allowed, fallback || null);
        this.replace(shown(name, now));
        this.done.set(`Guardado en ${name}.`);
      } catch (error) {
        // To see what there is now, and to be able to save.
        if ((error as { code?: string }).code === 'version_conflict') {
          this.replace(shown(name, await this.core.projectProviders(id)));
        }
        throw error;
      }
    });
  }

  protected saveStart(allowed: string[]): Promise<void> {
    return this.run(async () => {
      await this.core.saveDefaultProviders(allowed);
      this.done.set('Guardado para los proyectos nuevos.');
    });
  }

  /** Other models can be the fallback now. What is marked stays. */
  protected refresh(): Promise<void> {
    return this.run(async () => {
      for (const { saved } of this.projects()) {
        const { models, fallback } = await this.core.projectProviders(saved.project_id);
        const now = this.projects().find((one) => one.saved.project_id === saved.project_id);
        if (!now) continue;
        const kept = models.some((one) => one.id === now.fallback);
        this.replace({
          ...now,
          saved: { ...now.saved, models, fallback },
          fallback: kept ? now.fallback : '',
        });
      }
    });
  }

  protected choices(project: Project): FallbackChoice[] {
    return choices(project.saved.models, project.allowed);
  }

  private replace(project: Project): void {
    const id = project.saved.project_id;
    this.projects.update((all) => all.map((one) => (one.saved.project_id === id ? project : one)));
  }

  private async run(work: () => Promise<void>): Promise<void> {
    if (this.busy()) return;
    this.busy.set(true);
    this.problem.set(null);
    this.done.set('');
    try {
      await work();
    } catch (error) {
      this.problem.set(explain(error));
    }
    this.busy.set(false);
  }
}

function shown(name: string, saved: AllowedInProject): Project {
  return { name, saved, allowed: saved.allowed, fallback: saved.fallback ?? '' };
}

function change(allowed: string[], provider: string, marked: boolean): string[] {
  const others = allowed.filter((one) => one !== provider);
  return marked ? [...others, provider] : others;
}

/** Only a model of an allowed provider can be the fallback. */
function choices(models: FallbackChoice[], allowed: string[]): FallbackChoice[] {
  return models.filter((one) => allowed.includes(one.provider));
}
