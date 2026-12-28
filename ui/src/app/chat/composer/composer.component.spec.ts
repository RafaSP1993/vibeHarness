import type { ComponentFixture } from '@angular/core/testing';
import type { QuotePlace } from '../../generated/QuotePlace';
import { button, expectAccessible, render } from '../../testing';
import { ComposerComponent } from './composer.component';

describe('ComposerComponent', () => {
  const send = vi.fn<(text: string, quotes: QuotePlace[]) => Promise<string | null>>(() =>
    Promise.resolve('1'),
  );
  const show = async (running = false) => {
    const { page, fixture } = await render(ComposerComponent, {}, (created) => {
      created.componentRef.setInput('conversation', '1');
      created.componentRef.setInput('send', send);
      created.componentRef.setInput('running', running);
      return created.whenStable();
    });
    const box = page.querySelector('textarea') as HTMLTextAreaElement;
    const write = async (text: string) => {
      box.value = text;
      box.dispatchEvent(new Event('input'));
      await fixture.whenStable();
    };
    const enter = async (options: KeyboardEventInit = {}) => {
      const event = new KeyboardEvent('keydown', { key: 'Enter', cancelable: true, ...options });
      box.dispatchEvent(event);
      await fixture.whenStable();
      return event.defaultPrevented;
    };
    return { page, fixture, box, write, enter };
  };
  const move = async (fixture: ComponentFixture<unknown>, conversation: string | null) => {
    fixture.componentRef.setInput('conversation', conversation);
    await fixture.whenStable();
  };

  beforeEach(() => vi.clearAllMocks());

  it('sends with Enter but not while composing a character', async () => {
    const { box, write, enter } = await show();
    await write('Hola');
    expect(await enter({ isComposing: true })).toBe(false);
    expect(await enter({ shiftKey: true })).toBe(false);
    expect(await enter({ repeat: true })).toBe(true);
    expect(send).not.toHaveBeenCalled();
    expect(await enter()).toBe(true);
    expect(send.mock.calls).toEqual([['Hola', []]]);
    expect(box.value).toBe('');
  });

  it('keeps the text if the core refuses it', async () => {
    const { page, box, write } = await show();
    await write('Hola');
    for (const refuse of [() => Promise.resolve(null), () => Promise.reject(new Error('x'))]) {
      send.mockImplementationOnce(refuse);
      button(page, 'Enviar').click();
      await new Promise((done) => setTimeout(done));
      expect(box.value).toBe('Hola');
    }
  });

  it('does not send twice, and keeps what is written meanwhile', async () => {
    const { box, write, enter } = await show();
    let accept: (accepted: string) => void = () => undefined;
    send.mockReturnValueOnce(new Promise((done) => (accept = done)));
    await write('Hola');
    await enter();
    await enter();
    expect(send).toHaveBeenCalledOnce();
    await write('Hola, otra vez');
    accept('1');
    await new Promise((done) => setTimeout(done));
    expect(box.value).toBe('Hola, otra vez');
  });

  it('sends also during a reply, but nothing without text', async () => {
    const { page, fixture, write, enter } = await show(true);
    await write(' \n ');
    await enter();
    expect(button(page, 'Enviar').disabled).toBe(true);
    expect(send).not.toHaveBeenCalled();
    await write('Hola');
    await enter();
    expect(send).toHaveBeenCalledOnce();
    await write('Later');
    const stopped = vi.fn();
    fixture.componentInstance.stopped.subscribe(stopped);
    button(page, 'Detener').click();
    expect(stopped).toHaveBeenCalledOnce();
    expect(send).toHaveBeenCalledOnce();
  });

  it('paints the stop button apart, so that it goes away whole', async () => {
    const { page, fixture } = await show(true);
    expect(getComputedStyle(button(page, 'Detener')).willChange).toBe('transform');
    fixture.componentRef.setInput('running', false);
    await fixture.whenStable();
    expect(page.textContent).not.toContain('Detener');
  });

  it('takes what is written meanwhile to the new conversation', async () => {
    const { fixture, box, write, enter } = await show();
    await move(fixture, null);
    let accept: (accepted: string) => void = () => undefined;
    send.mockReturnValueOnce(new Promise((done) => (accept = done)));
    await write('Hola');
    await enter();
    await write('And more');
    await move(fixture, 'new');
    accept('new');
    await new Promise((done) => setTimeout(done));
    await fixture.whenStable();
    expect(box.value).toBe('And more');
    await move(fixture, null);
    expect(box.value).toBe('');
  });

  it('sends the quotes, which can be removed', async () => {
    const { page, fixture, write, enter } = await show();
    const quoted = (id: string) => ({
      place: { message_id: id, start: 0, end: 3 },
      text: `Text of ${id}`,
      author: 'model' as const,
    });
    const composer = fixture.componentInstance;
    composer.quote(quoted('a'));
    composer.quote(quoted('b'));
    await fixture.whenStable();
    expect(page.querySelectorAll('.quoted').length).toBe(2);
    await expectAccessible(page);
    page.querySelector<HTMLButtonElement>('[aria-label="Quitar la cita"]')?.click();
    await write('¿Seguro?');
    let accept: (accepted: string) => void = () => undefined;
    send.mockReturnValueOnce(new Promise((done) => (accept = done)));
    await enter();
    expect(send.mock.lastCall).toEqual(['¿Seguro?', [quoted('b').place]]);
    // This one is for the next message.
    composer.quote(quoted('c'));
    accept('1');
    await new Promise((done) => setTimeout(done));
    await fixture.whenStable();
    expect(page.querySelector('.quoted')?.textContent).toContain('Text of c');
    expect(page.textContent).not.toContain('Text of b');
    for (let i = 0; i < 12; i++) composer.quote(quoted(`${i}`));
    await fixture.whenStable();
    expect(page.querySelectorAll('.quoted').length).toBe(10);
    expect(page.textContent).toContain('10 citas');
  });

  it('takes back a text without losing what is written', async () => {
    const { page, fixture, box, write } = await show();
    await write('New');
    fixture.componentInstance.takeBack('Edited');
    await fixture.whenStable();
    expect(box.value).toBe('New\n\nEdited');
    expect(page.textContent).toContain('ya se había enviado');
  });

  it('keeps the text of each conversation', async () => {
    const { fixture, box, write } = await show();
    await write('One');
    await move(fixture, null);
    expect(box.value).toBe('');
    await write('Two');
    await move(fixture, '1');
    expect(box.value).toBe('One');
    await move(fixture, null);
    expect(box.value).toBe('Two');
  });
});
