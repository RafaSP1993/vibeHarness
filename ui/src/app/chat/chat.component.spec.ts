import type { ComponentFixture } from '@angular/core/testing';
import type { CoreService } from '../core/core.service';
import { button, field, refusal, render } from '../testing';
import { ChatComponent } from './chat.component';
import { FakeCore, page as messages, question, reply, settle } from './testing';

describe('ChatComponent', () => {
  let core: FakeCore;
  let page: HTMLElement;
  let fixture: ComponentFixture<ChatComponent>;
  const stable = async () => {
    await settle();
    await fixture.whenStable();
  };
  const start = async () => {
    ({ page, fixture } = await render(ChatComponent, core as unknown as CoreService));
    await stable();
  };
  const click = async (text: string) => {
    button(page, text).click();
    await stable();
  };
  const write = async (text: string) => {
    const box = page.querySelector('textarea') as HTMLTextAreaElement;
    box.value = text;
    box.dispatchEvent(new Event('input'));
    await stable();
    return box;
  };

  beforeEach(() => {
    core = new FakeCore();
  });

  it('starts a conversation with the chosen model', async () => {
    await start();
    expect(page.querySelector('h1')?.textContent).toContain('Nueva conversación');
    const model = field(page, 'Modelo') as unknown as HTMLSelectElement;
    expect(model.value).toBe('large');
    model.value = 'small';
    model.dispatchEvent(new Event('change'));
    core.page = messages([question('t', 'Hola', 'running')]);
    const box = await write('Hola');
    await click('Enviar');
    expect(core.createConversation.mock.calls[0].slice(1)).toEqual(['home', 'small']);
    expect(box.value).toBe('');
    expect(page.querySelector('h1')?.textContent).toContain('Hola');
    expect(page.querySelector('app-turn')?.textContent).toContain('Hola');
    expect(page.querySelector('[aria-current]')?.textContent).toContain('Hola');
    await click('Detener');
    expect(core.stopTurn.mock.calls).toEqual([['t']]);
  });

  it('keeps the text if the core refuses it, and says why', async () => {
    await start();
    core.sendMessage.mockRejectedValueOnce(refusal('message_too_large'));
    const box = await write('Hola');
    await click('Enviar');
    expect(box.value).toBe('Hola');
    expect(page.querySelector('footer [role=alert]')?.textContent).toContain('demasiado largo');
  });

  it('announces the end and not each word', async () => {
    core.writing('One', 1);
    await start();
    await click('Hola');
    const status = page.querySelector('main > [role=status]');
    core.delta(1, ' two');
    await stable();
    expect(page.textContent).toContain('One two');
    expect(status?.textContent).toBe('');
    core.page = messages([question('t', 'Hola'), reply('t', 'One two')]);
    core.changed(false);
    await stable();
    expect(status?.textContent).toBe('La respuesta ha terminado.');
    await click('Nueva conversación');
    expect(status?.textContent).toBe('');
    // An old end is not news.
    await click('Hola');
    expect(status?.textContent).toBe('');
  });

  it('announces a turn that ends at once', async () => {
    await start();
    await click('Hola');
    core.page = messages([question('t', 'Hola', 'failed')], {
      refusal: { turn_id: 't', reason: 'day_cost' },
    });
    await write('Hola');
    await click('Enviar');
    const status = page.querySelector('main > [role=status]');
    expect(status?.textContent).toContain('límite de gasto de hoy');
  });

  it('reads the models again if it could not', async () => {
    core.models.mockRejectedValueOnce(refusal('database_unavailable'));
    await start();
    expect(page.querySelector('footer [role=alert]')?.textContent).toContain('base de datos');
    await write('Hola');
    await click('Enviar');
    expect(core.createConversation.mock.calls[0].slice(1)).toEqual(['home', 'large']);
    expect(page.querySelector('footer [role=alert]')).toBeNull();
  });

  it('hides a conversation whose first message was refused', async () => {
    core.conversation.title = '';
    await start();
    expect(page.querySelector('.conversation')).toBeNull();
  });

  it('does not move the page while the user reads above', async () => {
    core.writing('One', 1);
    await start();
    const view = page.querySelector('.view') as HTMLElement;
    let height = 1000;
    Object.defineProperty(view, 'scrollHeight', { get: () => height });
    Object.defineProperty(view, 'clientHeight', { get: () => 400 });
    await click('Hola');
    expect(view.scrollTop).toBe(1000);
    view.scrollTop = 200;
    view.dispatchEvent(new Event('scroll'));
    height = 1100;
    core.delta(1, ' two');
    await stable();
    expect(view.scrollTop).toBe(200);
    view.scrollTop = 690;
    view.dispatchEvent(new Event('scroll'));
    core.delta(2, ' three');
    await stable();
    expect(view.scrollTop).toBe(1100);
  });

  it('keeps the place when it brings older messages', async () => {
    core.page = messages([question('b', 'Two')], { next_cursor: '7' });
    await start();
    await click('Hola');
    const view = page.querySelector('.view') as HTMLElement;
    let height = 1000;
    Object.defineProperty(view, 'scrollHeight', { get: () => height });
    view.scrollTop = 100;
    core.messages.mockImplementationOnce(() => {
      height = 1500;
      return Promise.resolve(messages([question('a', 'One')]));
    });
    await click('Ver mensajes anteriores');
    expect(view.scrollTop).toBe(600);
    expect(page.querySelectorAll('app-turn').length).toBe(2);
    expect(page.textContent).not.toContain('Ver mensajes anteriores');
  });

  it.each([
    [120_000, null, 'Hoy: 0,12 $', ''],
    [120_000, 5_000_000, 'Hoy: 0,12 $ de 5,00 $', ''],
    [4_000_000, 5_000_000, '4,00 $ de 5,00 $', 'Te queda poco'],
    [5_000_000, 5_000_000, '5,00 $ de 5,00 $', 'Has llegado'],
  ])('shows the spending of today: %i of %s', async (used, limit, text, warning) => {
    core.spent = { used, limit };
    await start();
    const today = page.querySelector('.today');
    expect(today?.textContent).toContain(text);
    expect(today?.textContent).toContain(warning);
    expect(today?.classList.contains('near')).toBe(warning !== '');
  });

  it('follows the news of all the conversations', async () => {
    await start();
    core.conversation.running = true;
    core.spent = { used: 130_000, limit: null };
    core.update({ type: 'changed', instance_id: 'other', running: true });
    core.update({ type: 'limit_warning', percent: 80 });
    await stable();
    expect(page.querySelector('.running')?.textContent).toBe('Respondiendo');
    expect(page.querySelector('.today')?.textContent).toContain('0,13 $');
  });

  it('brings more conversations and keeps them', async () => {
    core.conversations.mockResolvedValueOnce({ items: [core.conversation], next_cursor: 'c' });
    await start();
    const old = { ...core.conversation, id: 'old', title: 'Old' };
    core.conversations.mockResolvedValueOnce({ items: [old], next_cursor: null });
    await click('Ver más');
    expect(core.conversations.mock.lastCall).toEqual(['home', 'c']);
    core.conversations.mockImplementation((_, cursor) =>
      Promise.resolve(
        cursor
          ? { items: [old], next_cursor: null }
          : { items: [core.conversation], next_cursor: 'c' },
      ),
    );
    core.update({ type: 'changed', instance_id: 'chat', running: false });
    await stable();
    core.update({ type: 'reset' });
    await stable();
    const titles = [...page.querySelectorAll('.title')].map((title) => title.textContent);
    expect(titles).toEqual(['Hola', 'Old']);
    expect(page.textContent).not.toContain('Ver más');
  });

  it('tells what is wrong and which screen solves it', async () => {
    const failed = reply('t', '', 'failed');
    if (failed.call) failed.call.error = 'auth';
    core.page = messages([question('t', 'Hola', 'failed'), failed]);
    await start();
    await click('Hola');
    await click('Abrir las claves');
    expect(core.openProtected.mock.calls).toEqual([['keys']]);
    core.openProtected.mockRejectedValueOnce(refusal('window_unavailable'));
    await click('Abrir las claves');
    core.update({ type: 'reset' });
    await stable();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('ventana protegida');
    await click('Reintentar');
    expect(core.retryTurn.mock.calls).toEqual([['t']]);
  });

  it('says what it waits for', async () => {
    core.page = messages([question('t', 'Hola', 'running')]);
    await start();
    await click('Hola');
    core.update({ type: 'retrying', instance_id: 'chat', problem: 'overloaded', seconds: 4 });
    await stable();
    expect(page.textContent).toContain('saturado. Espera un poco. Se intenta otra vez en 4 s.');
  });

  it('gives a name to everything that can be used', async () => {
    core.page = messages([question('t', 'Hola', 'stopped')]);
    await start();
    await click('Hola');
    for (const element of page.querySelectorAll<HTMLElement>('button')) {
      expect(element.textContent.trim()).not.toBe('');
    }
    expect(field(page, 'Escribe un mensaje' /* the box */)).toBeTruthy();
    expect(page.querySelector('.view')?.getAttribute('aria-label')).toBe('Mensajes');
    expect(document.activeElement === page.querySelector('textarea')).toBe(page.isConnected);
  });
});
