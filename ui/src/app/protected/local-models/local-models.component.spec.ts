import type { ComponentFixture } from '@angular/core/testing';
import type { LocalModel } from '../../generated/LocalModel';
import { button, expectAccessible, field, refusal, render } from '../../testing';
import { LocalModelsComponent } from './local-models.component';

describe('LocalModelsComponent', () => {
  let running: boolean;
  let models: LocalModel[];
  const localModels = vi.fn(() => Promise.resolve({ running, models }));
  const saveLocalModel = vi.fn(() => Promise.resolve());
  const removeLocalModel = vi.fn(() => Promise.resolve());
  const changed = vi.fn();
  let page: HTMLElement;
  let fixture: ComponentFixture<LocalModelsComponent>;
  const show = async () => {
    const core = { localModels, saveLocalModel, removeLocalModel };
    ({ page, fixture } = await render(LocalModelsComponent, core));
    fixture.componentInstance.changed.subscribe(changed);
  };
  const click = async (text: string) => {
    button(page, text).click();
    await fixture.whenStable();
  };
  const context = () => field(page, 'Contexto') as unknown as HTMLSelectElement;
  const model = (more: Partial<LocalModel> = {}): LocalModel => ({
    name: 'qwen3:8b',
    id: null,
    context: null,
    contexts: [8192, 16384, 32768],
    ...more,
  });

  beforeEach(() => {
    vi.clearAllMocks();
    running = true;
    models = [model()];
  });

  it('saves an installed model with the usual context', async () => {
    await show();
    expect(page.textContent).toContain('qwen3:8b');
    expect([...context().options].map((one) => one.value)).toEqual(['8192', '16384', '32768']);
    expect(context().value).toBe('16384');
    await expectAccessible(page);
    models = [model({ id: 'q', context: 16384 })];
    await click('Usar');
    expect(saveLocalModel.mock.calls).toEqual([['qwen3:8b', 16384]]);
    expect(changed).toHaveBeenCalledOnce();
    expect(page.querySelector('[role=status]')?.textContent).toContain('qwen3:8b');
    expect(button(page, 'Quitar')).toBeTruthy();
  });

  it('starts with the largest one of a small model', async () => {
    models = [model({ contexts: [8192] })];
    await show();
    expect(context().value).toBe('8192');
  });

  it('changes the context of a saved one, and takes it out', async () => {
    models = [model({ id: 'q', context: 8192 })];
    await show();
    expect(context().value).toBe('8192');
    context().value = '32768';
    await click('Cambiar');
    expect(saveLocalModel.mock.calls).toEqual([['qwen3:8b', 32768]]);
    models = [model()];
    await click('Quitar');
    expect(removeLocalModel.mock.calls).toEqual([['q']]);
    expect(button(page, 'Usar')).toBeTruthy();
    expect(changed).toHaveBeenCalledTimes(2);
  });

  it('says that Ollama is closed, and looks again', async () => {
    running = false;
    models = [model({ id: 'q', context: 8192, contexts: [] })];
    await show();
    expect(page.textContent).toContain('Ollama no está abierto');
    expect(page.textContent).not.toContain('Ya no está');
    expect(button(page, 'Quitar')).toBeTruthy();
    running = true;
    models = [];
    await click('Buscar otra vez');
    expect(page.textContent).toContain('no tiene ningún modelo');
  });

  it('says why a model cannot be used', async () => {
    models = [
      model({ name: 'small', contexts: [] }),
      model({ name: 'gone', id: 'g', context: 8192, contexts: [] }),
    ];
    await show();
    expect(page.textContent).toContain('Lee muy poco texto');
    expect(page.textContent).toContain('Ya no está en Ollama');
    expect(page.querySelector('select')).toBeNull();
  });

  it('shows a model of the cloud as a problem', async () => {
    await show();
    saveLocalModel.mockRejectedValueOnce(refusal('local_model_in_cloud'));
    await click('Usar');
    expect(page.querySelector('[role=alert]')?.textContent).toContain('nube');
    expect(changed).not.toHaveBeenCalled();
  });
});
