import type { ComponentFixture } from '@angular/core/testing';
import type { ModelChoice } from '../../generated/ModelChoice';
import { button, expectAccessible, field, render } from '../../testing';
import { model } from '../testing';
import { ModelPickerComponent } from './model-picker.component';

describe('ModelPickerComponent', () => {
  const chosen = vi.fn();
  const listed = vi.fn();
  const opened = vi.fn();
  let page: HTMLElement;
  let fixture: ComponentFixture<ModelPickerComponent>;
  const show = async (models: ModelChoice[], current = 'large') => {
    const inputs = { models, model: current };
    ({ page, fixture } = await render(ModelPickerComponent, {}, undefined, { inputs }));
    fixture.componentInstance.chosen.subscribe(chosen);
    fixture.componentInstance.listed.subscribe(listed);
    fixture.componentInstance.opened.subscribe(opened);
  };
  const click = async (element: HTMLElement) => {
    element.click();
    await fixture.whenStable();
  };
  const panel = () => page.querySelector('.panel');

  beforeEach(() => vi.clearAllMocks());

  it('groups the models by provider with their price', async () => {
    await show([
      model('large', 'Large 4'),
      model('opus', 'Opus', { provider: 'anthropic', input_price: 5e6, output_price: 25e6 }),
      model('small', 'Small 4'),
      model('llama', 'Llama', { provider: 'ollama', input_price: 0, output_price: 0 }),
    ]);
    expect(button(page, 'Large 4').getAttribute('aria-expanded')).toBe('false');
    expect(panel()).toBeNull();
    await click(button(page, 'Large 4'));
    expect(listed).toHaveBeenCalledOnce();
    const groups = [...page.querySelectorAll('fieldset')].map((one) =>
      [...one.querySelectorAll('legend, label')].map((line) => line.textContent.trim()),
    );
    expect(groups).toEqual([
      ['Mistral', 'Large 4 1,00 $ / 3,00 $', 'Small 4 1,00 $ / 3,00 $'],
      ['Anthropic', 'Opus 5,00 $ / 25,00 $'],
      ['Ollama', 'Llama Gratis'],
    ]);
    expect(page.querySelector<HTMLInputElement>('input:checked')?.value).toBe('large');
    await expectAccessible(page);
  });

  it('chooses with the mouse and closes', async () => {
    await show([model('large', 'Large 4'), model('small', 'Small 4')]);
    await click(button(page, 'Large 4'));
    const small = page.querySelector<HTMLInputElement>('input[value=small]');
    small?.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
    await fixture.whenStable();
    expect(chosen.mock.calls).toEqual([['small']]);
    expect(panel()).toBeNull();
  });

  it('stays open while the keyboard chooses, until Escape', async () => {
    await show([model('large', 'Large 4'), model('small', 'Small 4')]);
    document.body.append(page);
    await click(button(page, 'Large 4'));
    await click(page.querySelector('input[value=small]') as HTMLElement);
    expect(chosen.mock.calls).toEqual([['small']]);
    panel()?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await fixture.whenStable();
    expect(panel()).toBeNull();
    expect(document.activeElement).toBe(button(page, 'Large 4'));
  });

  it('closes when the user goes to another place', async () => {
    await show([model('large', 'Large 4')]);
    await click(button(page, 'Large 4'));
    document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    await fixture.whenStable();
    expect(panel()).toBeNull();
  });

  it.each([
    ['no_key', 'Falta su clave', 'Añadir clave', 'keys'],
    ['not_allowed', 'no permite', 'Permitir en este proyecto', 'providers'],
  ] as const)('says why it cannot be used: %s', async (state, why, action, section) => {
    await show([
      model('opus', 'Opus', { provider: 'anthropic', state }),
      model('sonnet', 'Sonnet', { provider: 'anthropic', state }),
      model('large', 'Large 4'),
    ]);
    await click(button(page, 'Large 4'));
    expect(page.querySelectorAll('input')).toHaveLength(1);
    expect(page.querySelector('.other')?.textContent).toContain('Opus, Sonnet');
    expect(page.querySelector('.other')?.textContent).toContain(why);
    await expectAccessible(page);
    await click(button(page, action));
    expect(opened.mock.calls).toEqual([[section]]);
    expect(panel()).toBeNull();
  });

  it('says that none can be used', async () => {
    await show([model('large', 'Large 4', { state: 'no_key' })]);
    await click(button(page, 'Large 4'));
    expect(panel()?.textContent).toContain('Todavía no puedes usar ningún modelo');
    expect(() => field(page, 'Large 4')).toThrow();
  });
});
