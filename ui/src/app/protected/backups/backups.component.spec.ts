import type { ComponentFixture } from '@angular/core/testing';
import type { CoreService } from '../../core/core.service';
import type { BackupsState } from '../../generated/BackupsState';
import { button, expectAccessible, field, refusal, render } from '../../testing';
import { BackupsComponent } from './backups.component';

describe('BackupsComponent', () => {
  const at = new Date(2026, 11, 28, 20, 30).getTime();
  const state = (): BackupsState => ({
    folder: 'C:\\Copies',
    copies: [
      { name: 'b-daily.vhb', kind: 'daily', at, size: 2_500_000 },
      { name: 'a-manual.vhb', kind: 'manual', at: at - 86_400_000, size: 900 },
    ],
    problem: null,
    recovery_saved: true,
  });
  const KEY = 'INVENTED-RECOVERY-KEY';
  const core = {
    backups: vi.fn<CoreService['backups']>(),
    createBackup: vi.fn<CoreService['createBackup']>(),
    pickBackupsFolder: vi.fn<CoreService['pickBackupsFolder']>(),
    restoreBackup: vi.fn<CoreService['restoreBackup']>(),
    recoveryKey: vi.fn<CoreService['recoveryKey']>(),
    recoveryKeySaved: vi.fn<CoreService['recoveryKeySaved']>(),
    retention: vi.fn<CoreService['retention']>(),
    saveRetention: vi.fn<CoreService['saveRetention']>(),
    previewRetention: vi.fn<CoreService['previewRetention']>(),
  };
  let page: HTMLElement;
  let fixture: ComponentFixture<BackupsComponent>;
  const start = async () => {
    ({ page, fixture } = await render(BackupsComponent, core));
  };
  const click = async (text: string) => {
    button(page, text).click();
    await fixture.whenStable();
  };
  /** Also what is not text, such as the attributes. */
  const everything = () => new XMLSerializer().serializeToString(page);
  const alert = () => page.querySelector('[role=alert]')?.textContent;

  beforeEach(() => {
    for (const mock of Object.values(core)) mock.mockReset();
    core.backups.mockImplementation(() => Promise.resolve(state()));
    core.createBackup.mockResolvedValue();
    core.pickBackupsFolder.mockResolvedValue();
    core.restoreBackup.mockResolvedValue();
    core.recoveryKey.mockResolvedValue(KEY);
    core.recoveryKeySaved.mockResolvedValue();
    core.retention.mockResolvedValue(null);
    core.saveRetention.mockResolvedValue();
    core.previewRetention.mockResolvedValue(0);
  });

  it('shows the folder and the copies', async () => {
    await start();
    expect(page.textContent).toContain('C:\\Copies');
    const rows = [...page.querySelectorAll('tbody tr')].map((row) => row.textContent);
    expect(rows[0]).toMatch(/28 dic 2026, 20:30\s*Diaria\s*2,5 MB/);
    expect(rows[1]).toMatch(/27 dic 2026, 20:30\s*Hecha por ti\s*1 KB/);
    await expectAccessible(page);
    await click('Cambiar');
    expect(core.pickBackupsFolder).toHaveBeenCalledOnce();
    expect(core.backups).toHaveBeenCalledTimes(2);
  });

  it('makes a copy and says if it fails', async () => {
    await start();
    core.createBackup.mockRejectedValueOnce(refusal('backup_folder_missing'));
    await click('Copiar ahora');
    expect(alert()).toContain('La carpeta de las copias no está');
    await click('Copiar ahora');
    expect(alert()).toBeUndefined();
    expect(page.querySelector('[role=status]')?.textContent).toContain('Copia hecha');
  });

  it('shows the last failure of the daily copy', async () => {
    core.backups.mockResolvedValue({ ...state(), copies: [], problem: 'backup_folder_missing' });
    await start();
    expect(alert()).toContain('La carpeta de las copias no está');
    expect(page.textContent).toContain('Todavía no hay copias');
  });

  it('asks for the recovery key only when it is needed, and keeps a wrong one', async () => {
    await start();
    const [first] = page.querySelectorAll<HTMLButtonElement>('tbody button');
    core.restoreBackup.mockRejectedValueOnce(refusal('backup_needs_recovery'));
    first.click();
    await fixture.whenStable();
    expect(core.restoreBackup.mock.lastCall).toEqual(['b-daily.vhb', null]);
    const box = field(page, 'Clave de recuperación');
    expect(alert()).toContain('otra clave');
    await expectAccessible(page);
    box.value = ' WRONG ';
    core.restoreBackup.mockRejectedValueOnce(refusal('backup_bad_recovery'));
    await click('Restaurar con esta clave');
    expect(core.restoreBackup.mock.lastCall).toEqual(['b-daily.vhb', 'WRONG']);
    expect(alert()).toContain('no es correcta');
    expect(field(page, 'Clave de recuperación').value).toBe(' WRONG ');
  });

  it('hides the recovery key after a minute, also from the page', async () => {
    await start();
    expect(everything()).not.toContain(KEY);
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    try {
      button(page, 'Ver la clave de recuperación').click();
      await vi.advanceTimersByTimeAsync(5);
      expect(page.textContent).toContain(KEY);
      await vi.advanceTimersByTimeAsync(59_000);
      expect(page.textContent).toContain(KEY);
      await vi.advanceTimersByTimeAsync(1_100);
      expect(everything()).not.toContain(KEY);
    } finally {
      vi.useRealTimers();
    }
  });

  it('hides the key and remembers that the user saved it', async () => {
    core.backups.mockResolvedValue({ ...state(), recovery_saved: false });
    await start();
    expect(page.textContent).toContain('Todavía no has guardado');
    await click('Ver la clave de recuperación');
    await expectAccessible(page);
    core.backups.mockResolvedValue(state());
    await click('Ya la he guardado');
    expect(core.recoveryKeySaved).toHaveBeenCalledOnce();
    expect(everything()).not.toContain(KEY);
    expect(page.textContent).not.toContain('Todavía no has guardado');
    await click('Ver la clave de recuperación');
    await click('Ocultar');
    expect(everything()).not.toContain(KEY);
  });

  it('says how many conversations a shorter time deletes, before saving', async () => {
    core.previewRetention.mockResolvedValue(12);
    await start();
    const time = field(page, 'Conservar las conversaciones') as unknown as HTMLSelectElement;
    expect(time.selectedOptions[0].textContent).toContain('Siempre');
    const choose = async (value: string) => {
      time.value = value;
      time.dispatchEvent(new Event('change'));
      await fixture.whenStable();
    };
    await choose('90');
    expect(core.previewRetention.mock.calls).toEqual([[90]]);
    expect(page.textContent).toContain('12 conversaciones');
    expect(core.saveRetention).not.toHaveBeenCalled();
    await expectAccessible(page);
    await click('Guardar');
    expect(core.saveRetention.mock.calls).toEqual([[90]]);
    core.previewRetention.mockResolvedValue(1);
    await choose('30');
    expect(page.textContent).toContain('1 conversación');
    // A longer time deletes nothing.
    await choose('');
    expect(core.previewRetention).toHaveBeenCalledTimes(2);
    await click('Guardar');
    expect(core.saveRetention.mock.lastCall).toEqual([null]);
  });

  it('does not save without knowing what it deletes', async () => {
    core.previewRetention.mockRejectedValue(refusal('database_unavailable'));
    await start();
    const time = field(page, 'Conservar las conversaciones') as unknown as HTMLSelectElement;
    time.value = '30';
    time.dispatchEvent(new Event('change'));
    await fixture.whenStable();
    expect(alert()).toContain('base de datos');
    expect(button(page, 'Guardar').disabled).toBe(true);
  });
});
