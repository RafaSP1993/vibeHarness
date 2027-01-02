import { TestBed } from '@angular/core/testing';
import { CoreService } from '../core/core.service';
import type { Conversation } from '../generated/Conversation';
import type { MessagePage } from '../generated/MessagePage';
import { refusal } from '../testing';
import { OpenConversation } from './open-conversation';
import { FakeCore, page, question, reply, settle, waiting } from './testing';

describe('OpenConversation', () => {
  let core: FakeCore;
  let open: OpenConversation;
  const text = () =>
    open
      .turns()
      .at(-1)
      ?.reply?.parts.map((part) => part.text);
  /** The next reading waits until the test answers it. */
  const slow = () => {
    let answer: (page: MessagePage) => void = () => undefined;
    core.messages.mockReturnValueOnce(new Promise((done) => (answer = done)));
    return (value: MessagePage) => answer(value);
  };

  beforeEach(() => {
    core = new FakeCore();
    TestBed.configureTestingModule({
      providers: [OpenConversation, { provide: CoreService, useValue: core }],
    });
    open = TestBed.inject(OpenConversation);
  });

  it('watches before it reads', async () => {
    await open.open('chat');
    const [watched] = core.watch.mock.invocationCallOrder;
    expect(core.openUpdates.mock.invocationCallOrder[0]).toBeLessThan(watched);
    expect(watched).toBeLessThan(core.messages.mock.invocationCallOrder[0]);
    expect(core.watch.mock.calls).toEqual([[['chat']]]);
  });

  it('a reload in the middle of a reply ends with the same text', async () => {
    const answer = slow();
    const opening = open.open('chat');
    await settle();
    // These arrive before the answer, which already has the first one.
    core.delta(0, 'One ');
    core.delta(1, 'two ');
    core.writing('One ', 1);
    answer(core.page);
    await opening;
    expect(text()).toEqual(['One two ']);
    core.delta(2, 'three');
    core.part(1);
    core.delta(3, 'four', 1);
    expect(text()).toEqual(['One two three', 'four']);
    expect(open.running()).toBe('t');
    core.page = page([question('t', 'Hola'), reply('t', 'One two three')]);
    core.changed(false);
    await settle();
    expect(text()).toEqual(['One two three']);
    expect(open.running()).toBeNull();
  });

  it('ignores fragments it already has', async () => {
    core.writing('One ', 1);
    await open.open('chat');
    core.part(0);
    core.delta(0, 'One ');
    core.update({ type: 'part_delta', message_id: 'x', position: 0, fragment: 1, text: 'x' });
    expect(text()).toEqual(['One ']);
  });

  it('adds nothing to a reply that ended', async () => {
    core.page = page([question('t', 'Hola'), reply('t', 'One')]);
    await open.open('chat');
    core.delta(0, 'One');
    expect(text()).toEqual(['One']);
  });

  it('reads again if a fragment or a part is missing', async () => {
    core.writing('One ', 1);
    await open.open('chat');
    core.writing('One two three', 3);
    core.delta(2, 'three');
    await settle();
    expect(text()).toEqual(['One two three']);
    core.part(2);
    await settle();
    expect(core.messages).toHaveBeenCalledTimes(3);
  });

  it('reads again what changed while it was reading', async () => {
    const answer = slow();
    const opening = open.open('chat');
    await settle();
    core.changed();
    core.update({ type: 'reset' });
    const old = page([question('t', 'Hola', 'running')]);
    core.page = page([question('t', 'Hola'), reply('t', 'One')]);
    answer(old);
    await opening;
    expect(text()).toEqual(['One']);
    expect(core.messages).toHaveBeenCalledTimes(2);
  });

  it('does not show the answer of another conversation', async () => {
    const answer = slow();
    const first = open.open('other');
    await settle();
    core.page = page([question('t', 'Hola')]);
    const second = open.open('chat');
    answer(page([question('x', 'Other')]));
    await Promise.all([first, second]);
    await settle();
    expect(open.turns().map((turn) => turn.id)).toEqual(['t']);
  });

  it('ignores the changes of other conversations', async () => {
    await open.open('chat');
    core.update({ type: 'changed', instance_id: 'other', running: true });
    core.update({ type: 'retrying', instance_id: 'other', problem: 'network', seconds: 2 });
    expect(core.messages).toHaveBeenCalledOnce();
    expect(open.retrying()).toBeNull();
  });

  it('says what it waits for until there is something new', async () => {
    await open.open('chat');
    core.update({ type: 'retrying', instance_id: 'chat', problem: 'overloaded', seconds: 4 });
    expect(open.retrying()).toMatchObject({ problem: 'overloaded', seconds: 4 });
    core.changed();
    expect(open.retrying()).toBeNull();
  });

  it('keeps the older messages when it reads again', async () => {
    core.page = page([question('b', 'Two')], { next_cursor: '7' });
    await open.open('chat');
    core.page = page([question('a', 'One')]);
    await open.showOlder();
    expect(core.messages.mock.lastCall).toEqual(['chat', '7']);
    expect(open.older()).toBeNull();
    core.page = page([question('b', 'Two'), question('c', 'Three')], { next_cursor: '7' });
    core.changed();
    await settle();
    expect(open.turns().map((turn) => turn.id)).toEqual(['a', 'b', 'c']);
    expect(open.older()).toBeNull();
    // Nothing in common: there could be messages between them.
    core.page = page([question('z', 'Last')], { next_cursor: '9' });
    core.changed();
    await settle();
    expect(open.turns().map((turn) => turn.id)).toEqual(['z']);
    expect(open.older()).toBe('9');
    core.messages.mockRejectedValueOnce(refusal('database_unavailable'));
    await open.showOlder();
    expect(open.problem()?.explanation).toContain('base de datos');
  });

  it('creates the conversation with its first message', async () => {
    await open.open(null);
    core.sendMessage.mockRejectedValueOnce(refusal('context_too_large'));
    expect(await open.send('Hola', 'home', 'large')).toBeNull();
    expect(open.problem()?.explanation).toContain('ya no cabe');
    expect(await open.send('Hola', 'home', 'large')).toBe('chat');
    // The same identifiers, so that nothing is created twice.
    expect(core.createConversation.mock.calls[0]).toEqual(core.createConversation.mock.calls[1]);
    expect(core.sendMessage.mock.calls[0]).toEqual(core.sendMessage.mock.calls[1]);
    expect(core.sendMessage.mock.calls[0].slice(1)).toEqual(['chat', 'Hola', [], 'large']);
    expect(open.id()).toBe('chat');
    expect(await open.send('Hola', 'home', 'large')).toBe('chat');
    expect(core.sendMessage.mock.calls[2][0]).not.toBe(core.sendMessage.mock.calls[1][0]);
  });

  it('makes another conversation if the model changes', async () => {
    await open.open(null);
    core.sendMessage.mockRejectedValue(refusal('context_too_large'));
    await open.send('Hola', 'home', 'small');
    await open.send('Hola', 'home', 'large');
    const [first, second] = core.createConversation.mock.calls;
    expect([first[2], second[2]]).toEqual(['small', 'large']);
    expect(second[0]).not.toBe(first[0]);
  });

  it('does not use the identifier of a message in another conversation', async () => {
    await open.open(null);
    let created: (value: Conversation) => void = () => undefined;
    core.createConversation.mockReturnValueOnce(new Promise((done) => (created = done)));
    const sending = open.send('Hola', 'home', 'large');
    await open.open('other');
    created({ ...core.conversation, id: 'new' });
    expect(await sending).toBe('new');
    expect(open.id()).toBe('other');
    await open.send('Hola', 'home', 'large');
    const [first, second] = core.sendMessage.mock.calls;
    expect([first[1], second[1]]).toEqual(['new', 'other']);
    expect(second[0]).not.toBe(first[0]);
  });

  it('retries once with a double click', async () => {
    core.page = page([question('t', 'Hola', 'stopped')]);
    await open.open('chat');
    await Promise.all([open.retry('t', 'large'), open.retry('t', 'large')]);
    expect(core.retryTurn).toHaveBeenCalledOnce();
  });

  it('stops and tries again', async () => {
    core.writing('One', 1);
    await open.open('chat');
    await open.stop();
    expect(core.stopTurn.mock.calls).toEqual([['t']]);
    core.retryTurn.mockRejectedValueOnce(refusal('turn_not_retryable'));
    await open.retry('t', 'large');
    expect(open.problem()?.explanation).toContain('ya no se puede');
    core.page = page([question('t', 'Hola')]);
    await open.retry('t', 'large');
    expect(open.problem()).toBeNull();
    await open.stop();
    expect(core.stopTurn).toHaveBeenCalledOnce();
  });

  it('explains why it cannot open', async () => {
    core.messages.mockRejectedValueOnce(refusal('not_found'));
    await open.open('chat');
    expect(open.problem()?.explanation).toContain('ya no existe');
    // The next good reading solves it.
    core.changed();
    await settle();
    expect(open.problem()).toBeNull();
    core.watch.mockRejectedValueOnce(refusal('something'));
    await open.open('chat');
    expect(open.problem()?.explanation).toContain('inesperado');
  });

  it('reads the messages that wait with the others', async () => {
    core.queue = [waiting('w')];
    await open.open('chat');
    expect(open.waiting().map((one) => one.id)).toEqual(['w']);
    core.queue = [waiting('w'), waiting('x', { held: true })];
    core.update({ type: 'queue_changed', instance_id: 'other' });
    core.update({ type: 'queue_changed', instance_id: 'chat' });
    await settle();
    expect(core.waiting).toHaveBeenCalledTimes(2);
    expect(open.waiting().length).toBe(2);
    await open.open('other');
    core.queue = [];
    await open.open(null);
    expect(open.waiting()).toEqual([]);
  });

  it('sends the quotes and the model, and the same message again with the same identifier', async () => {
    await open.open('chat');
    const quote = { message_id: 'm', start: 0, end: 2 };
    core.sendMessage.mockRejectedValueOnce(refusal('queue_full'));
    expect(await open.send('Hola', 'home', 'small', [quote])).toBeNull();
    expect(open.problem()?.explanation).toContain('10 mensajes');
    await open.send('Hola', 'home', 'small', [quote]);
    const [first, second] = core.sendMessage.mock.calls;
    expect(first).toEqual(second);
    expect(first.slice(1)).toEqual(['chat', 'Hola', [quote], 'small']);
    core.sendMessage.mockRejectedValueOnce(refusal('database_unavailable'));
    await open.send('Hola', 'home', 'small');
    await open.send('Hola', 'home', 'large');
    // Another message with the same text.
    expect(core.sendMessage.mock.calls[3][0]).not.toBe(core.sendMessage.mock.calls[2][0]);
  });

  it('changes what waits and reads it again', async () => {
    core.queue = [waiting('w')];
    await open.open('chat');
    expect(await open.edit('w', 1, 'New')).toBe(true);
    await open.remove('w');
    await open.sendNow('w');
    expect(core.editWaiting.mock.calls).toEqual([['w', 1, 'New']]);
    expect(core.removeWaiting.mock.calls).toEqual([['w']]);
    expect(core.sendNow.mock.calls).toEqual([['w']]);
    core.editWaiting.mockRejectedValueOnce(refusal('already_sent'));
    core.queue = [];
    expect(await open.edit('w', 1, 'New')).toBe(false);
    expect(open.waiting()).toEqual([]);
    expect(open.problem()?.explanation).toContain('ya se ha enviado');
  });
});
