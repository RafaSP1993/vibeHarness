import { TestBed } from '@angular/core/testing';
import { CoreService } from '../core/core.service';
import type { AppStatus } from '../generated/AppStatus';
import { StatusComponent } from './status.component';

async function show(appStatus: () => Promise<AppStatus>): Promise<HTMLElement> {
  TestBed.configureTestingModule({
    providers: [{ provide: CoreService, useValue: { appStatus } }],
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
      }),
    );
    const values = [...page.querySelectorAll('dd')].map((value) => value.textContent?.trim());
    expect(values).toEqual(['0.1.0', '3.55.0', '7']);
    expect(page.querySelector('[role=alert]')).toBeNull();
  });

  it('warns when the audit log was changed', async () => {
    const page = await show(() =>
      Promise.resolve({
        app_version: '0.1.0',
        sqlite_version: '3.55.0',
        starts: 7,
        audit_intact: false,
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
});
