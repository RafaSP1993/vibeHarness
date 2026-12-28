import type { ComponentFixture } from '@angular/core/testing';
import { ChatComponent } from '../chat/chat.component';
import { FakeCore, page as messages, question, reply, settle } from '../chat/testing';
import type { CoreService } from '../core/core.service';
import type { ConversationPage } from '../generated/ConversationPage';
import type { FoundConversation } from '../generated/FoundConversation';
import { button, expectAccessible, field, refusal, render } from '../testing';

describe('The projects in the main window', () => {
  let core: FakeCore;
  let page: HTMLElement;
  let fixture: ComponentFixture<ChatComponent>;
  const home = { id: 'home', name: 'Personal', version: 1 };
  const work = { id: 'work', name: 'Trabajo', version: 4 };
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
  const option = async (of: string, text: string) => {
    page.querySelector<HTMLButtonElement>(`[aria-label="Opciones de ${of}"]`)?.click();
    await stable();
    await click(text);
  };
  const project = () => field(page, 'Proyecto') as unknown as HTMLSelectElement;
  const choose = async (id: string) => {
    project().value = id;
    project().dispatchEvent(new Event('change'));
    await stable();
  };
  const press = async (key: string) => {
    document.activeElement?.dispatchEvent(
      new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
    );
    await stable();
  };
  const write = (label: string, text: string) => {
    const input = field(page, label);
    input.value = text;
    input.dispatchEvent(new Event('input'));
  };
  const rename = async (text: string) => {
    write('Nombre', text);
    await press('Enter');
  };
  const titles = () => [...page.querySelectorAll('.title')].map((title) => title.textContent);
  const heading = () => page.querySelector('h1')?.textContent.trim();

  beforeEach(() => {
    core = new FakeCore();
    core.projects.mockResolvedValue([home, work]);
    core.conversations.mockImplementation((id) => {
      const mine = { ...core.conversation, project_id: id, id: `${id}-chat`, title: `Of ${id}` };
      return Promise.resolve({ items: [mine], next_cursor: null });
    });
  });

  it('shows the conversations of each project and remembers the open one', async () => {
    await start();
    expect(project().value).toBe('home');
    expect(titles()).toEqual(['Of home']);
    await click('Of home');
    await choose('work');
    expect(titles()).toEqual(['Of work']);
    expect(heading()).toBe('Nueva conversación');
    await choose('home');
    expect(heading()).toBe('Of home');
    expect(core.watch.mock.lastCall).toEqual([['home-chat']]);
    await expectAccessible(page);
  });

  it('ignores a late answer of the previous project', async () => {
    await start();
    let late: (page: ConversationPage) => void = () => undefined;
    core.conversations.mockReturnValueOnce(new Promise((done) => (late = done)));
    core.update({ type: 'changed', instance_id: 'x', running: false });
    await stable();
    await choose('work');
    late({ items: [{ ...core.conversation, title: 'Late' }], next_cursor: 'c' });
    await stable();
    expect(titles()).toEqual(['Of work']);
    expect(page.textContent).not.toContain('Ver más');
  });

  it('starts the new conversations in the chosen project', async () => {
    await start();
    await choose('work');
    const box = page.querySelector('textarea') as HTMLTextAreaElement;
    box.value = 'Hola';
    box.dispatchEvent(new Event('input'));
    await stable();
    await click('Enviar');
    expect(core.createConversation.mock.calls[0].slice(1)).toEqual(['work', 'large']);
  });

  it('renames a conversation in place with the keyboard', async () => {
    await start();
    await option('Of home', 'Cambiar nombre');
    expect(document.activeElement).toBe(field(page, 'Nombre'));
    await expectAccessible(page);
    await press('Escape');
    expect(titles()).toEqual(['Of home']);
    expect(core.renameConversation).not.toHaveBeenCalled();
    expect(document.activeElement?.getAttribute('aria-label')).toBe('Opciones de Of home');

    await option('Of home', 'Cambiar nombre');
    core.renameConversation.mockRejectedValueOnce(refusal('version_conflict'));
    await rename('Better');
    expect(field(page, 'Nombre').value).toBe('Better');
    expect(page.querySelector('aside [role=alert]')?.textContent).toContain('en otro sitio');
    await press('Enter');
    expect(core.renameConversation.mock.lastCall).toEqual(['home-chat', 1, 'Better']);
    expect(titles()).toEqual(['Better']);
    expect(page.querySelector('aside [role=alert]')).toBeNull();
  });

  it('deletes a conversation only if the core says so', async () => {
    await start();
    await click('Of home');
    core.deleteConversation.mockResolvedValueOnce(false);
    await option('Of home', 'Borrar');
    expect(heading()).toBe('Of home');
    core.conversations.mockResolvedValue({ items: [], next_cursor: null });
    await click('Borrar');
    expect(core.deleteConversation.mock.calls).toEqual([['home-chat'], ['home-chat']]);
    expect(titles()).toEqual([]);
    expect(heading()).toBe('Nueva conversación');
  });

  it('forgets the conversations that the core deleted', async () => {
    await start();
    core.conversations.mockResolvedValue({ items: [], next_cursor: null });
    core.update({ type: 'reset' });
    await stable();
    expect(titles()).toEqual([]);
  });

  it('creates, renames and deletes projects', async () => {
    await start();
    await option('Personal', 'Nuevo proyecto');
    core.createProject.mockRejectedValueOnce(refusal('database_unavailable'));
    await rename('Casa');
    const created = { id: core.createProject.mock.calls[0][0], name: 'Casa', version: 1 };
    core.projects.mockResolvedValue([created, home, work]);
    await press('Enter');
    // The same identifier, so that it is not created twice.
    expect(core.createProject.mock.calls[1]).toEqual(core.createProject.mock.calls[0]);
    expect(project().value).toBe(created.id);

    await choose('work');
    await option('Trabajo', 'Cambiar nombre');
    expect(field(page, 'Nombre').value).toBe('Trabajo');
    core.projects.mockResolvedValue([home, { ...work, name: 'Oficina', version: 5 }]);
    await rename('Oficina');
    expect(core.renameProject.mock.calls).toEqual([['work', 4, 'Oficina']]);
    expect(project().selectedOptions[0].textContent).toContain('Oficina');

    core.projects.mockResolvedValue([home]);
    await option('Oficina', 'Borrar proyecto');
    expect(core.deleteProject.mock.calls).toEqual([['work']]);
    expect(project().value).toBe('home');
    expect(titles()).toEqual(['Of home']);
  });

  it('opens the instructions and keeps the unsent message', async () => {
    await start();
    const box = page.querySelector('textarea') as HTMLTextAreaElement;
    box.value = 'Unsent';
    box.dispatchEvent(new Event('input'));
    await option('Personal', 'Instrucciones');
    expect(page.querySelector('app-instructions')?.textContent).toContain('Personal');
    expect(page.querySelector<HTMLElement>(':scope > main')?.hidden).toBe(true);
    await click('Cerrar');
    expect(page.querySelector('app-instructions')).toBeNull();
    expect(page.querySelector('textarea')?.value).toBe('Unsent');
  });

  it('marks the first message that used other instructions', async () => {
    const used = (turn: string, instructions: number | null) => {
      const message = reply(turn, 'Sí');
      if (message.call) message.call.instructions = instructions;
      return [question(turn, 'Hola'), message];
    };
    core.page = messages([used('a', 1), used('b', 1), used('c', 2), used('d', 2)].flat());
    await start();
    await click('Of home');
    const marks = [...page.querySelectorAll('app-turn')].map((turn) =>
      turn.textContent.includes('Instrucciones actualizadas'),
    );
    expect(marks).toEqual([false, false, true, false]);
  });

  describe('searching', () => {
    const found = (title: string): FoundConversation => ({
      conversation: { ...core.conversation, id: title, title },
      excerpt: [
        { text: 'a ', marked: false },
        { text: '<b>song</b>', marked: true },
      ],
    });
    beforeEach(() => vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] }));
    afterEach(() => vi.useRealTimers());
    const after = async (time: number) => {
      await vi.advanceTimersByTimeAsync(time);
      fixture.detectChanges();
    };
    const open = async () => {
      const fake = core as unknown as CoreService;
      const wait = () => vi.advanceTimersByTimeAsync(5);
      ({ page, fixture } = await render(ChatComponent, fake, wait));
      await after(5);
    };

    it('waits for the user to stop writing', async () => {
      await open();
      write('Buscar', 's');
      await after(150);
      write('Buscar', 'song');
      core.search.mockResolvedValueOnce([found('Summer')]);
      await after(199);
      expect(core.search).not.toHaveBeenCalled();
      await after(1);
      expect(core.search.mock.calls).toEqual([['home', 'song']]);
      expect(titles()).toEqual(['Summer']);
      expect(page.querySelector('mark')?.textContent).toBe('<b>song</b>');
      vi.useRealTimers();
      await expectAccessible(page);
      await click('Summer');
      expect(heading()).toBe('Summer');
      write('Buscar', '');
      await stable();
      expect(titles()).toEqual(['Of home']);
      expect(heading()).toBe('Summer');
    });

    it('leaves the search when a notification changes the project', async () => {
      await open();
      write('Buscar', 'song');
      core.search.mockResolvedValueOnce([found('Summer')]);
      await after(200);
      const conversation = { ...core.conversation, id: 'work-chat', project_id: 'work' };
      core.update({ type: 'open', conversation });
      await after(5);
      expect(field(page, 'Buscar').value).toBe('');
      expect(titles()).toEqual(['Of work']);
    });

    it('ignores an old answer', async () => {
      await open();
      let late: (found: FoundConversation[]) => void = () => undefined;
      core.search.mockReturnValueOnce(new Promise((done) => (late = done)));
      write('Buscar', 'old');
      await after(200);
      core.search.mockResolvedValueOnce([found('New')]);
      write('Buscar', 'new');
      await after(200);
      late([found('Old')]);
      await after(1);
      expect(titles()).toEqual(['New']);
    });

    it('says when there is nothing, or a problem', async () => {
      await open();
      write('Buscar', 'x');
      await after(200);
      expect(page.querySelector('aside')?.textContent).toContain('No hay conversaciones');
      core.search.mockRejectedValueOnce(refusal('database_unavailable'));
      write('Buscar', 'y');
      await after(200);
      expect(page.querySelector('aside [role=alert]')?.textContent).toContain('base de datos');
    });
  });
});
