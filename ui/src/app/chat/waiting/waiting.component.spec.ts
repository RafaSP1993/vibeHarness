import type { WaitingMessage } from '../../generated/WaitingMessage';
import { button, expectAccessible, field, render } from '../../testing';
import { model, question, waiting } from '../testing';
import { WaitingComponent } from './waiting.component';

describe('WaitingComponent', () => {
  const save = vi.fn<(id: string, version: number, text: string) => Promise<boolean>>();
  const show = async (messages: WaitingMessage[], more = {}) => {
    const models = [model('small', 'Small 4')];
    const inputs = {
      conversation: 'chat',
      messages,
      models,
      model: 'large',
      last: null,
      save,
      ...more,
    };
    const { page, fixture } = await render(WaitingComponent, {}, undefined, { inputs });
    const outputs = { sentNow: vi.fn(), removed: vi.fn(), late: vi.fn() };
    fixture.componentInstance.sentNow.subscribe(outputs.sentNow);
    fixture.componentInstance.removed.subscribe(outputs.removed);
    fixture.componentInstance.late.subscribe(outputs.late);
    const click = async (text: string) => {
      button(page, text).click();
      await fixture.whenStable();
    };
    const write = (text: string) => {
      const box = field(page, 'Mensaje en espera');
      box.value = text;
      box.dispatchEvent(new Event('input'));
    };
    const receive = async (messages: WaitingMessage[], conversation: string | null = 'chat') => {
      fixture.componentRef.setInput('conversation', conversation);
      fixture.componentRef.setInput('messages', messages);
      await fixture.whenStable();
    };
    return { page, click, write, receive, ...outputs };
  };

  beforeEach(() => save.mockReset().mockResolvedValue(true));

  it('shows each message in order with its quote and model', async () => {
    const source = { message_id: 'm', author: 'model' as const };
    const quotes = [{ kind: 'quote' as const, text: 'The quote', source }];
    const { page, sentNow, removed, click } = await show([
      waiting('a', { quotes, model_id: 'small' }),
      waiting('b', { model_id: 'large' }),
    ]);
    const [first, second] = page.querySelectorAll('li');
    expect(first.textContent).toContain('En espera');
    expect(first.textContent).toContain('The quote');
    expect(first.textContent).toContain('Small 4');
    expect(second.textContent).not.toContain('Small 4');
    await expectAccessible(page);
    first.querySelector<HTMLButtonElement>('.now')?.click();
    second.querySelector<HTMLButtonElement>('.remove')?.click();
    expect(sentNow.mock.calls).toEqual([['a']]);
    expect(removed.mock.calls).toEqual([['b']]);
    await click('Text of a').catch(() => undefined);
  });

  it.each([
    ['interrupted', 'Sin enviar: la app se cerró'],
    ['failed', 'Sin enviar: la respuesta falló'],
    ['completed', 'Sin enviar'],
  ] as const)('says why it is held after a turn that is %s', async (status, text) => {
    const [last] = [{ ...question('t', 'x'), turn_status: status }];
    const { page } = await show([waiting('a', { held: true })], { last: last.turn_status });
    expect(page.querySelector('.state')?.textContent.trim()).toBe(text);
  });

  it('edits in place, and only closes if it was saved', async () => {
    const { page, click, write, receive } = await show([waiting('a')]);
    await click('Editar');
    await expectAccessible(page);
    expect(document.activeElement).toBe(field(page, 'Mensaje en espera'));
    write('New');
    save.mockResolvedValueOnce(false);
    await click('Guardar');
    // The version of now, if there is a newer one.
    await receive([waiting('a', { version: 2 })]);
    expect(field(page, 'Mensaje en espera').value).toBe('New');
    await click('Guardar');
    expect(save.mock.calls).toEqual([
      ['a', 1, 'New'],
      ['a', 2, 'New'],
    ]);
    expect(page.querySelector('textarea')).toBeNull();
    await click('Editar');
    write('Other');
    await click('Cancelar');
    expect(page.querySelector('textarea')).toBeNull();
    expect(save).toHaveBeenCalledTimes(2);
  });

  it('keeps an edit in its conversation while the user looks at another', async () => {
    const { page, click, write, receive, late } = await show([waiting('a')]);
    await click('Editar');
    write('Private');
    await receive([], null);
    await receive([waiting('b')], 'other');
    expect(page.querySelector('textarea')).toBeNull();
    // It is being read.
    await receive([], null);
    await receive([waiting('a')]);
    expect(field(page, 'Mensaje en espera').value).toBe('Private');
    await receive([], null);
    expect(late).not.toHaveBeenCalled();
    await receive([]);
    expect(late.mock.calls).toEqual([['Private']]);
  });

  it('gives back what was written if the message is sent meanwhile', async () => {
    const { page, click, write, receive, late } = await show([waiting('a'), waiting('b')]);
    page.querySelector<HTMLButtonElement>('li .edit')?.click();
    await receive([waiting('a'), waiting('b')]);
    write('New');
    await receive([waiting('b')]);
    expect(late.mock.calls).toEqual([['New']]);
    expect(page.querySelector('textarea')).toBeNull();
    await click('Editar');
    await receive([]);
    // Without changes there is nothing to give back.
    expect(late).toHaveBeenCalledOnce();
  });
});
