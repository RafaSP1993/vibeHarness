import type { ComponentFixture } from '@angular/core/testing';
import type { CoreService } from '../../core/core.service';
import type { AllowedInProject } from '../../generated/AllowedInProject';
import { button, expectAccessible, field, refusal, render } from '../../testing';
import { ProvidersComponent } from './providers.component';

describe('ProvidersComponent', () => {
  let saved: AllowedInProject;
  const domains = vi.fn(() =>
    Promise.resolve([{ project_id: 'p', name: '<b>Personal</b>', hosts: [] }]),
  );
  const projectProviders = vi.fn(() => Promise.resolve(saved));
  const saveProjectProviders = vi.fn<CoreService['saveProjectProviders']>(
    (_, version, allowed, fallback) =>
      Promise.resolve({ ...saved, version: version + 1, allowed, fallback }),
  );
  const defaultProviders = vi.fn(() => Promise.resolve(['mistral']));
  const saveDefaultProviders = vi.fn(() => Promise.resolve());
  const running = true;
  const local = { name: 'qwen3', id: null, context: null, contexts: [8192] };
  let page: HTMLElement;
  let fixture: ComponentFixture<ProvidersComponent>;
  const show = async () => {
    const core = { domains, projectProviders, saveProjectProviders };
    ({ page, fixture } = await render(ProvidersComponent, {
      ...core,
      defaultProviders,
      saveDefaultProviders,
      localModels: () => Promise.resolve({ running, models: [local] }),
      saveLocalModel: () => Promise.resolve(),
    }));
  };
  const box = (id: string) => page.querySelector<HTMLInputElement>(`#${id}`) as HTMLInputElement;
  const click = async (element: HTMLElement) => {
    element.click();
    await fixture.whenStable();
  };
  const save = () => click(page.querySelector('form [type=submit]') as HTMLElement);
  const fallback = () => field(page, 'Modelo de reserva') as unknown as HTMLSelectElement;
  const names = () => [...fallback().options].map((one) => one.textContent.trim());

  beforeEach(() => {
    vi.clearAllMocks();
    const models = [
      { id: 'large', name: 'Large 4', provider: 'mistral' },
      { id: 'opus', name: 'Opus', provider: 'anthropic' },
    ];
    saved = { project_id: 'p', allowed: ['mistral'], fallback: null, version: 3, models };
  });

  it('shows what each project allows, without a fallback at the start', async () => {
    await show();
    expect(page.querySelector('legend')?.textContent).toBe('<b>Personal</b>');
    expect([box('mistral-p').checked, box('anthropic-p').checked]).toEqual([true, false]);
    expect(names()).toEqual(['Ninguno', 'Large 4']);
    expect(fallback().value).toBe('');
    await expectAccessible(page);
  });

  it('saves the providers and the fallback', async () => {
    await show();
    await click(box('anthropic-p'));
    expect(names()).toEqual(['Ninguno', 'Large 4', 'Opus']);
    fallback().value = 'opus';
    fallback().dispatchEvent(new Event('change'));
    await fixture.whenStable();
    await save();
    await save();
    expect(saveProjectProviders.mock.calls).toEqual([
      ['p', 3, ['mistral', 'anthropic'], 'opus'],
      ['p', 4, ['mistral', 'anthropic'], 'opus'],
    ]);
    expect(page.querySelector('[role=status]')?.textContent).toContain('Guardado en');
  });

  it('takes out a fallback whose provider is no longer allowed', async () => {
    saved.fallback = 'large';
    await show();
    expect(fallback().value).toBe('large');
    await click(box('mistral-p'));
    expect(names()).toEqual(['Ninguno']);
    await save();
    expect(saveProjectProviders.mock.calls).toEqual([['p', 3, [], null]]);
  });

  it('shows what there is now if it changed in another place', async () => {
    await show();
    await click(box('openai-p'));
    saveProjectProviders.mockRejectedValueOnce(refusal('version_conflict'));
    saved = { ...saved, version: 7, allowed: ['gemini'] };
    await save();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('otro sitio');
    expect([box('gemini-p').checked, box('openai-p').checked]).toEqual([true, false]);
    await save();
    expect(saveProjectProviders.mock.lastCall).toEqual(['p', 7, ['gemini'], null]);
  });

  it('keeps what is marked if it cannot be saved', async () => {
    await show();
    await click(box('openai-p'));
    saveProjectProviders.mockRejectedValueOnce(refusal('database_unavailable'));
    await save();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('base de datos');
    expect(box('openai-p').checked).toBe(true);
  });

  it('chooses the ones of new projects', async () => {
    await show();
    await click(box('ollama-new'));
    await click(button(page, 'Guardar para los nuevos'));
    expect(saveDefaultProviders.mock.calls).toEqual([[['mistral', 'ollama']]]);
    expect(page.querySelector('[role=status]')?.textContent).toContain('proyectos nuevos');
  });

  it('offers a new local model as fallback, and keeps what is marked', async () => {
    await show();
    await click(box('ollama-p'));
    saved = {
      ...saved,
      models: [...saved.models, { id: 'q', name: 'qwen3', provider: 'ollama' }],
    };
    await click(button(page, 'Usar'));
    expect(box('ollama-p').checked).toBe(true);
    expect(names()).toEqual(['Ninguno', 'Large 4', 'qwen3']);
  });
});
