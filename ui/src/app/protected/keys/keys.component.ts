import { Component, inject, signal } from '@angular/core';
import { CoreService } from '../../core/core.service';
import { Problem, explain } from '../../core/errors';
import type { ProviderKey } from '../../generated/ProviderKey';
import { ProblemComponent } from '../../shared/problem.component';

const NAMES: Partial<Record<string, string>> = {
  anthropic: 'Anthropic',
  gemini: 'Google Gemini',
  mistral: 'Mistral',
  openai: 'OpenAI',
};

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

  constructor() {
    void this.load();
  }

  protected name(provider: string): string {
    return NAMES[provider] ?? provider;
  }

  protected save(event: Event, provider: string, host: string, field: HTMLInputElement): void {
    event.preventDefault();
    const key = field.value;
    field.value = '';
    const saving = this.core.setProviderKey(provider, host.trim(), key);
    void this.finish(saving, `Clave guardada para ${this.name(provider)}.`);
  }

  protected delete(provider: string): void {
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

  private async finish(work: Promise<void>, done: string): Promise<void> {
    this.done.set('');
    this.problem.set(null);
    try {
      await work;
      this.done.set(done);
    } catch (error) {
      this.problem.set(explain(error));
    }
    await this.load();
  }

  private async load(): Promise<void> {
    try {
      this.keys.set(await this.core.providerKeys());
    } catch (error) {
      this.problem.set(explain(error));
    }
  }
}
