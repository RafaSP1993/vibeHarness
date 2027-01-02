import type { ComponentFixture } from '@angular/core/testing';
import type { CoreService } from '../core/core.service';
import { button, expectAccessible, field, refusal, render } from '../testing';
import { ChatComponent } from './chat.component';
import { FakeCore, model, page as messages, question, reply, settle, waiting } from './testing';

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
  const picker = () => page.querySelector<HTMLElement>('app-model-picker button') as HTMLElement;
  const shownModel = () => picker().textContent;
  const pick = async (id: string) => {
    if (!page.querySelector('.panel')) picker().click();
    await stable();
    page.querySelector<HTMLElement>(`input[value=${id}]`)?.click();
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
    expect(shownModel()).toContain('Large 4');
    await pick('small');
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

  it('opens the statistics in the place of the messages', async () => {
    await start();
    const messages = page.querySelector<HTMLElement>('main:has(.view)');
    await click('Estadísticas');
    expect(page.querySelector('app-stats')?.textContent).toContain('No hay llamadas');
    expect(messages?.hidden).toBe(true);
    await click('Hola');
    expect(page.querySelector('app-stats')).toBeNull();
    expect(messages?.hidden).toBe(false);
    await click('Estadísticas');
    await click('Cerrar');
    expect(messages?.hidden).toBe(false);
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

  it('opens the conversation of a notification, also of another project', async () => {
    core.projects.mockResolvedValue([
      { id: 'home', name: 'Personal', version: 1 },
      { id: 'work', name: 'Trabajo', version: 1 },
    ]);
    await start();
    const conversation = { ...core.conversation, id: 'far', project_id: 'work', title: 'Lejos' };
    core.conversations.mockResolvedValue({ items: [conversation], next_cursor: null });
    core.update({ type: 'open', conversation });
    await stable();
    expect(core.messages.mock.lastCall?.[0]).toBe('far');
    expect(core.conversations.mock.lastCall?.[0]).toBe('work');
    expect(core.models.mock.calls).toEqual([['home'], ['work']]);
    expect(page.querySelector('h1')?.textContent).toContain('Lejos');
    expect(page.querySelector('[aria-current]')?.textContent).toContain('Lejos');
    const read = core.messages.mock.calls.length;
    // It is already on the screen.
    core.update({ type: 'open', conversation });
    await stable();
    expect(core.messages.mock.calls.length).toBe(read);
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
    expect(core.retryTurn.mock.calls).toEqual([['t', 'large']]);
    await pick('small');
    await click('Reintentar');
    expect(core.retryTurn.mock.lastCall).toEqual(['t', 'small']);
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

  it('changes the model inside a conversation', async () => {
    core.conversation.model_id = 'small';
    await start();
    await click('Hola');
    expect(shownModel()).toContain('Small 4');
    await write('One');
    await click('Enviar');
    await pick('large');
    await write('Two');
    await click('Enviar');
    expect(core.sendMessage.mock.calls.map((call) => call[4])).toEqual(['small', 'large']);
    await click('Nueva conversación');
    expect(shownModel()).toContain('Large 4');
  });

  it('keeps the model that can no longer be chosen until the user changes it', async () => {
    core.conversation.model_id = 'retired';
    await start();
    await click('Hola');
    expect(shownModel()).toContain('El de antes');
    await write('One');
    await click('Enviar');
    expect(core.sendMessage.mock.calls[0][4]).toBeNull();
  });

  it('starts with a model that can be used', async () => {
    core.models.mockResolvedValue([
      model('opus', 'Opus', { provider: 'anthropic', state: 'no_key' }),
      model('large', 'Large 4'),
    ]);
    await start();
    expect(shownModel()).toContain('Large 4');
  });

  it('says once that a new provider will receive the conversation', async () => {
    const opus = model('opus', 'Opus', { provider: 'anthropic' });
    core.models.mockResolvedValue([model('large', 'Large 4'), model('small', 'Small 4'), opus]);
    core.page = messages([question('t', 'Hola'), reply('t', 'Good')]);
    await start();
    const newcomer = () => page.querySelector('.newcomer')?.textContent.trim();
    // Nothing was said yet in a new one.
    await pick('opus');
    expect(newcomer()).toBe('');
    await click('Hola');
    await pick('small');
    expect(newcomer()).toBe('');
    await pick('opus');
    expect(newcomer()).toBe('Anthropic recibirá toda esta conversación.');
    await expectAccessible(page);
    const second = reply('t2', 'Fine');
    if (second.call) second.call.model = 'Opus';
    core.page = messages([...core.page.items, question('t2', 'Two'), second]);
    await write('Two');
    await click('Enviar');
    expect(newcomer()).toBe('');
    await pick('large');
    await pick('opus');
    expect(newcomer()).toBe('');
  });

  it('keeps the text and reads the list again if the project no longer allows the provider', async () => {
    await start();
    await click('Hola');
    core.sendMessage.mockRejectedValueOnce(refusal('provider_not_allowed'));
    core.models.mockResolvedValue([model('large', 'Large 4', { state: 'not_allowed' })]);
    const box = await write('One');
    await click('Enviar');
    expect(box.value).toBe('One');
    expect(page.querySelector('footer [role=alert]')?.textContent).toContain('no permite');
    picker().click();
    await stable();
    await click('Permitir en este proyecto');
    expect(core.openProtected.mock.calls).toEqual([['providers']]);
  });

  it('does not start with a model that the other project cannot use', async () => {
    await start();
    await pick('small');
    expect(shownModel()).toContain('Small 4');
    core.models.mockResolvedValue([
      model('large', 'Large 4'),
      model('small', 'Small 4', { state: 'not_allowed' }),
    ]);
    window.dispatchEvent(new Event('focus'));
    await stable();
    expect(shownModel()).toContain('Large 4');
  });

  it('reads the projects again when the user comes back to the window', async () => {
    await start();
    core.projects.mockClear();
    window.dispatchEvent(new Event('focus'));
    await stable();
    // Changing the providers gives the project another version.
    expect(core.projects).toHaveBeenCalledOnce();
  });

  it('reads the models again when the user comes back to the window', async () => {
    await start();
    core.models.mockResolvedValue([model('new', 'New 5')]);
    window.dispatchEvent(new Event('focus'));
    await stable();
    expect(shownModel()).toContain('New 5');
  });

  it('quotes the selected text, and shows where a quote comes from', async () => {
    const asked = question('u', 'Sure?');
    const source = { message_id: 't-reply', author: 'model' as const };
    asked.parts.unshift({ kind: 'quote', text: 'big', source });
    core.page = messages([question('t', 'Hola'), reply('t', 'A **big** boat'), asked]);
    await start();
    await click('Hola');
    // It is not in the simulated browser.
    Range.prototype.getClientRects = () => [] as unknown as DOMRectList;
    const strong = page.querySelector('strong') as HTMLElement;
    document.getSelection()?.selectAllChildren(strong);
    document.dispatchEvent(new Event('selectionchange'));
    await stable();
    await click('Citar');
    expect(page.querySelector('footer .quoted')?.textContent).toContain('big');
    expect(document.activeElement).toBe(page.querySelector('textarea'));
    document.getSelection()?.removeAllRanges();
    document.dispatchEvent(new Event('selectionchange'));
    await stable();
    expect(page.querySelector('.cite')).toBeNull();
    await expectAccessible(page);
    await write('This one');
    await click('Enviar');
    expect(core.sendMessage.mock.calls[0][3]).toEqual([
      { message_id: 't-reply', start: 4, end: 7 },
    ]);

    const shown = vi.fn();
    Element.prototype.scrollIntoView = shown;
    page.querySelector<HTMLButtonElement>('.question .quoted')?.click();
    await stable();
    expect(shown.mock.contexts).toEqual([page.querySelector('[data-message="t-reply"]')]);
  });

  it('reads the older messages to find the source of a quote', async () => {
    const asked = question('u', 'Sure?');
    asked.parts.unshift({
      kind: 'quote',
      text: 'big',
      source: { message_id: 't-question', author: 'user' },
    });
    core.page = messages([asked], { next_cursor: '5' });
    core.messages.mockImplementation((_, cursor) =>
      Promise.resolve(cursor ? messages([question('t', 'A big boat')]) : core.page),
    );
    await start();
    await click('Hola');
    const shown = vi.fn();
    Element.prototype.scrollIntoView = shown;
    page.querySelector<HTMLButtonElement>('.quoted')?.click();
    await stable();
    expect(shown.mock.contexts).toEqual([page.querySelector('[data-message="t-question"]')]);
  });

  it('shows what waits and gives back an edit that comes late', async () => {
    core.page = messages([question('t', 'Hola', 'running')]);
    core.queue = [waiting('w')];
    await start();
    await click('Hola');
    expect(page.querySelector('app-waiting')?.textContent).toContain('Text of w');
    await click('Editar');
    const box = field(page, 'Mensaje en espera');
    box.value = 'Changed';
    box.dispatchEvent(new Event('input'));
    core.editWaiting.mockRejectedValueOnce(refusal('already_sent'));
    core.queue = [];
    await click('Guardar');
    expect(page.querySelector('app-waiting li')).toBeNull();
    expect(page.querySelector('textarea')?.value).toBe('Changed');
  });

  it('does not take an edit to another conversation', async () => {
    core.page = messages([question('t', 'Hola', 'running')]);
    core.queue = [waiting('w')];
    await start();
    await click('Hola');
    await click('Editar');
    const box = field(page, 'Mensaje en espera');
    box.value = 'Private';
    box.dispatchEvent(new Event('input'));
    await click('Nueva conversación');
    expect(page.querySelector('textarea')?.value).toBe('');
    await click('Hola');
    expect(field(page, 'Mensaje en espera').value).toBe('Private');
  });
});
