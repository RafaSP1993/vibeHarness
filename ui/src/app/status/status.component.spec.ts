import { TestBed } from '@angular/core/testing';
import { CoreService } from '../core/core.service';
import type { AppStatus } from '../generated/AppStatus';
import type { BackupsNotice } from '../generated/BackupsNotice';
import { button, expectAccessible, refusal, render } from '../testing';
import { StatusComponent } from './status.component';

async function show(appStatus: () => Promise<AppStatus>): Promise<HTMLElement> {
  TestBed.configureTestingModule({
    providers: [
      { provide: CoreService, useValue: { appStatus, backupsNotice: () => Promise.resolve(null) } },
    ],
  });
  const fixture = TestBed.createComponent(StatusComponent);
  await fixture.whenStable();
  return fixture.nativeElement as HTMLElement;
}

describe('StatusComponent', () => {
  it('shows that it is loading', async () => {
    const page = await show(() => new Promise(() => undefined));
    expect(page.querySelector('[role=status]')?.textContent).toContain('Abriendo');
  });

  it('shows the versions and the number of starts', async () => {
    const page = await show(() =>
      Promise.resolve({
        app_version: '0.1.0',
        sqlite_version: '3.55.0',
        starts: 7,
        audit_intact: true,
        demo: false,
      }),
    );
    expect(page.textContent).not.toContain('simulado');
    const values = [...page.querySelectorAll('dd')].map((value) => value.textContent?.trim());
    expect(values).toEqual(['0.1.0', '3.55.0', '7']);
    expect(page.querySelector('[role=alert]')).toBeNull();
  });

  it('says that it is the demo', async () => {
    const status = { app_version: '1', sqlite_version: '1', starts: 1, audit_intact: true };
    const page = await show(() => Promise.resolve({ ...status, demo: true }));
    expect(page.textContent).toContain('el modelo es simulado');
  });

  it('warns when the audit log was changed', async () => {
    const page = await show(() =>
      Promise.resolve({
        app_version: '0.1.0',
        sqlite_version: '3.55.0',
        starts: 7,
        audit_intact: false,
        demo: false,
      }),
    );
    expect(page.querySelector('[role=alert]')?.textContent).toContain('registro de seguridad');
    expect(page.textContent).not.toContain('Todo funciona');
  });

  it.each([
    ['database_too_new', 'versión más nueva'],
    ['database_damaged', 'dañada'],
    ['database_unavailable', 'No se puede usar'],
    ['something_else', 'error inesperado'],
  ])('explains the error %s', async (code, text) => {
    const message = 'reason: C:\\data\\vibeharness.db <b>x</b>';
    const page = await show(() => Promise.reject({ code, message, retryable: false }));
    const alert = page.querySelector('[role=alert]');
    expect(alert?.textContent).toContain(text);
    expect(alert?.textContent).toContain(message);
  });

  it('shows an error that does not come from the core', async () => {
    const page = await show(() => Promise.reject(new Error('no connection')));
    expect(page.querySelector('[role=alert]')?.textContent).toContain('no connection');
  });

  it('opens each section of the protected window', async () => {
    const appStatus = () =>
      Promise.resolve({
        app_version: '1',
        sqlite_version: '1',
        starts: 1,
        audit_intact: true,
        demo: false,
      });
    const openProtected = vi.fn(() => Promise.resolve());
    const { page, fixture } = await render(StatusComponent, {
      appStatus,
      openProtected,
      backupsNotice: () => Promise.resolve(null),
    });
    for (const text of [
      'Acciones por aprobar',
      'Claves',
      'Proveedores',
      'Sitios permitidos',
      'Límites',
      'Copias',
    ]) {
      button(page, text).click();
    }
    expect(openProtected.mock.calls).toEqual([
      ['approvals'],
      ['keys'],
      ['providers'],
      ['domains'],
      ['limits'],
      ['backups'],
    ]);

    openProtected.mockRejectedValueOnce(refusal('window_unavailable'));
    button(page, 'Claves').click();
    await fixture.whenStable();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('ventana protegida');
  });

  it('warns about the copies until the user solves it', async () => {
    const backupsNotice = vi.fn<CoreService['backupsNotice']>(() => Promise.resolve('old'));
    const openProtected = vi.fn(() => Promise.resolve());
    const status = { app_version: '1', sqlite_version: '1', starts: 1, audit_intact: true };
    const { page, fixture } = await render(StatusComponent, {
      appStatus: () => Promise.resolve({ ...status, demo: false }),
      backupsNotice,
      openProtected,
    });
    const back = async (notice: BackupsNotice | null) => {
      backupsNotice.mockResolvedValueOnce(notice);
      window.dispatchEvent(new Event('focus'));
      // The answer comes before the change of the screen.
      await new Promise((done) => setTimeout(done));
      await fixture.whenStable();
    };
    expect(page.textContent).toContain('de los últimos 3 días');
    button(page, 'Ver las copias').click();
    await back('key_not_saved');
    expect(page.textContent).toContain('Guarda la clave de recuperación');
    await expectAccessible(page);
    button(page, 'Ver la clave').click();
    expect(openProtected.mock.calls).toEqual([['backups'], ['backups']]);
    await back('restore_undone');
    expect(page.textContent).toContain('no se pudo abrir');
    await back(null);
    expect(page.querySelector('.alert')).toBeNull();
    fixture.destroy();
    window.dispatchEvent(new Event('focus'));
    expect(backupsNotice).toHaveBeenCalledTimes(4);
  });
});
