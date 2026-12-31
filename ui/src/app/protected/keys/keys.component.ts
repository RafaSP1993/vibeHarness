import { Component, inject, signal } from '@angular/core';
import { CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import type { ProviderKey } from '../../generated/ProviderKey';
import { ProblemComponent } from '../../shared/problem.component';
import { providerName } from '../../shared/providers';

/** What each provider does with the messages, and the page to see it. Checked on 2026-12-28. */
const NOTICES: Partial<Record<string, { text: string; page: string }>> = {
  anthropic: {
    text: 'La API se paga aparte de tu suscripción a Claude. Anthropic no entrena con estos datos sin tu permiso. Con Opus 5.6 los guarda 30 días.',
    page: 'platform.claude.com',
  },
  gemini: {
    text: 'Usa un proyecto con facturación. En el nivel gratuito, Google puede usar tus mensajes para mejorar sus productos.',
    page: 'aistudio.google.com',
  },
  mistral: {
    text: 'Mistral puede guardar tus mensajes durante un tiempo. Para que no los use para mejorar sus modelos, abre su panel, entra en «Privacy» y desactiva «Anonymous improvement data».',
    page: 'admin.mistral.ai',
  },
  openai: {
    text: 'Se paga aparte de ChatGPT. OpenAI no entrena con estos datos por defecto. Puede guardarlos hasta 30 días para vigilar abusos.',
    page: 'platform.openai.com',
  },
};

interface Offered {
  id: string;
  name: string;
  marked: boolean;
}

@Component({
  selector: 'app-keys',
  imports: [ProblemComponent],
  templateUrl: './keys.component.html',
})
export class KeysComponent {
  private readonly core = inject(CoreService);

  protected readonly keys = signal<ProviderKey[]>([]);
  protected readonly problem = signal<Problem | null>(null);
  protected readonly done = signal('');
  protected readonly name = providerName;
  protected readonly notices = NOTICES;
  /** The projects that could start to use the provider of the key that was just saved. */
  protected readonly offer = signal<{ provider: string; projects: Offered[] } | null>(null);

  constructor() {
    void this.load();
  }

  protected save(event: Event, provider: string, host: string, field: HTMLInputElement): void {
    event.preventDefault();
    const key = field.value;
    field.value = '';
    this.offer.set(null);
    const saving = this.core.setProviderKey(provider, host.trim(), key);
    void this.finish(saving, `Clave guardada para ${this.name(provider)}.`, provider);
  }

  protected mark(id: string, marked: boolean): void {
    this.offer.update(
      (offer) =>
        offer && {
          ...offer,
          projects: offer.projects.map((one) => (one.id === id ? { ...one, marked } : one)),
        },
    );
  }

  /** In the marked projects. The others stay as they were. */
  protected async allow(): Promise<void> {
    const offer = this.offer();
    if (!offer) return;
    this.problem.set(null);
    try {
      for (const { id, marked } of offer.projects) {
        if (!marked) continue;
        const { version, allowed, fallback } = await this.core.projectProviders(id);
        const wanted = [...allowed, offer.provider];
        await this.core.saveProjectProviders(id, version, wanted, fallback);
      }
      this.offer.set(null);
      this.done.set(`Los proyectos marcados ya pueden usar ${this.name(offer.provider)}.`);
    } catch (error) {
      this.problem.set(explain(error));
    }
  }

  protected delete(provider: string): void {
    this.offer.set(null);
    const deleting = this.core.deleteProviderKey(provider);
    void this.finish(deleting, `Clave borrada de ${this.name(provider)}.`);
  }

  protected async openPanel(provider: string): Promise<void> {
    this.problem.set(null);
    try {
      await this.core.openPrivacyPanel(provider);
    } catch (error) {
      this.problem.set(explain(error));
    }
  }

  private async finish(work: Promise<void>, done: string, saved?: string): Promise<void> {
    this.done.set('');
    this.problem.set(null);
    try {
      await work;
      this.done.set(done);
      if (saved) await this.offerIn(saved);
    } catch (error) {
      this.problem.set(explain(error));
    }
    await this.load();
  }

  private async offerIn(provider: string): Promise<void> {
    const projects = await this.core.domains();
    const read = projects.map(async ({ project_id: id, name }) => {
      const { allowed } = await this.core.projectProviders(id);
      return { id, name, marked: false, allowed: allowed.includes(provider) };
    });
    const without = (await Promise.all(read)).filter((one) => !one.allowed);
    if (without.length) this.offer.set({ provider, projects: without });
  }

  private async load(): Promise<void> {
    try {
      this.keys.set(await this.core.providerKeys());
    } catch (error) {
      this.problem.set(explain(error));
    }
  }
}
