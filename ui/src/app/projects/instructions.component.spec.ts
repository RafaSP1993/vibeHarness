import { type ComponentFixture, TestBed } from '@angular/core/testing';
import { FakeCore, settle } from '../chat/testing';
import type { CoreService } from '../core/core.service';
import { button, expectAccessible, field, refusal, render } from '../testing';
import { InstructionsComponent } from './instructions.component';
import { Workspace } from './workspace';

describe('InstructionsComponent', () => {
  let core: FakeCore;
  let page: HTMLElement;
  let fixture: ComponentFixture<InstructionsComponent>;
  const stable = async () => {
    await settle();
    await fixture.whenStable();
  };
  const start = async () => {
    const project = { id: 'home', name: 'Personal', version: 1 };
    const options = { inputs: { project }, providers: [Workspace] };
    const fake = core as unknown as CoreService;
    ({ page, fixture } = await render(InstructionsComponent, fake, undefined, options));
    await stable();
  };
  const again = async () => {
    fixture.destroy();
    fixture = TestBed.createComponent(InstructionsComponent);
    fixture.componentRef.setInput('project', { id: 'home', name: 'Personal', version: 1 });
    page = fixture.nativeElement as HTMLElement;
    await stable();
  };
  const click = async (text: string) => {
    button(page, text).click();
    await stable();
  };
  const box = () => field(page, 'Instrucciones');
  const write = async (text: string) => {
    box().value = text;
    box().dispatchEvent(new Event('input'));
    await stable();
  };

  beforeEach(() => {
    core = new FakeCore();
  });

  it('saves the text and counts its characters', async () => {
    await start();
    expect(box().value).toBe('Be brief');
    expect(page.textContent).toContain('8 de 16.000');
    expect(button(page, 'Guardar').disabled).toBe(true);
    await write('Be kind 👍');
    expect(page.textContent).toContain('9 de 16.000');
    await click('Guardar');
    expect(core.saveInstructions.mock.calls).toEqual([['home', 1, 'Be kind 👍']]);
    expect(page.querySelector('[role=status]')?.textContent).toContain('Guardadas');
    expect(button(page, 'Guardar').disabled).toBe(true);
    await expectAccessible(page);
  });

  it('does not send a text that is too long', async () => {
    await start();
    await write('x'.repeat(16_001));
    expect(button(page, 'Guardar').disabled).toBe(true);
    expect(page.textContent).toContain('Sobra 1');
  });

  it('keeps what is not saved after closing and opening', async () => {
    await start();
    await write('Not yet');
    await again();
    expect(box().value).toBe('Not yet');
    await click('Guardar');
    await again();
    expect(box().value).toBe('Be brief');
  });

  it.each([
    ['Guardar el mío', 'Mine', 3],
    ['Quedarme con el otro', 'Theirs', 2],
  ])('shows both texts if it changed in another place: %s', async (choice, result, version) => {
    await start();
    await write('Mine');
    core.saveInstructions.mockRejectedValueOnce(refusal('version_conflict'));
    core.instructions.mockResolvedValueOnce({ version: 2, body: 'Theirs', at: 0 });
    await click('Guardar');
    expect(box().value).toBe('Mine');
    expect(page.querySelector('.other')?.textContent).toContain('Theirs');
    await expectAccessible(page);
    await click(choice);
    expect(box().value).toBe(result);
    expect(page.querySelector('.other')).toBeNull();
    expect(core.saveInstructions.mock.calls.slice(1)).toEqual(
      version === 3 ? [['home', 2, 'Mine']] : [],
    );
  });

  it('keeps the text if it cannot be saved', async () => {
    await start();
    await write('Mine');
    core.saveInstructions.mockRejectedValueOnce(refusal('database_unavailable'));
    await click('Guardar');
    expect(box().value).toBe('Mine');
    expect(page.querySelector('[role=alert]')?.textContent).toContain('base de datos');
  });

  it('shows the differences of an older version and brings it back', async () => {
    core.instructions.mockResolvedValue({ version: 2, body: 'a\nnew', at: 0 });
    core.instructionsHistory.mockResolvedValue([
      { version: 2, body: 'a\nnew', at: 0 },
      { version: 1, body: 'a\nold', at: 0 },
    ]);
    await start();
    await click('Versiones anteriores');
    await click('Versión 1');
    expect(page.querySelector('ins')?.textContent).toContain('new');
    expect(page.querySelector('del')?.textContent).toContain('old');
    await expectAccessible(page);
    await write('Not yet');
    expect(button(page, 'Recuperar esta versión').disabled).toBe(true);
    await write('a\nnew');
    await click('Recuperar esta versión');
    expect(core.saveInstructions.mock.calls).toEqual([['home', 2, 'a\nold']]);
    expect(box().value).toBe('a\nold');
  });

  it('says that there are no older versions', async () => {
    await start();
    await click('Versiones anteriores');
    expect(page.textContent).toContain('Todavía no hay');
  });
});
