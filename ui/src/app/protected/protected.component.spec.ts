import { TestBed } from '@angular/core/testing';
import { CoreService } from '../core/core.service';
import { ProtectedComponent } from './protected.component';

const never = () => new Promise<never>(() => undefined);
const core = {
  approvals: never,
  providerKeys: never,
  domains: never,
  budgets: never,
  backups: never,
  retention: never,
  defaultProviders: never,
  localModels: never,
};

async function show(section: string): Promise<HTMLElement> {
  TestBed.configureTestingModule({ providers: [{ provide: CoreService, useValue: core }] });
  const fixture = TestBed.createComponent(ProtectedComponent);
  fixture.componentRef.setInput('section', section);
  await fixture.whenStable();
  return fixture.nativeElement as HTMLElement;
}

describe('ProtectedComponent', () => {
  it.each([
    ['approvals', 'Acciones por aprobar'],
    ['keys', 'Claves de los proveedores'],
    ['providers', 'Proveedores de cada proyecto'],
    ['domains', 'Sitios permitidos'],
    ['limits', 'Límites de gasto'],
    ['backups', 'Copias y borrado'],
  ])('shows only the section %s', async (section, title) => {
    const page = await show(section);
    const titles = [...page.querySelectorAll('h1')].map((heading) => heading.textContent.trim());
    expect(titles).toEqual([title]);
    expect(page.querySelector('[role=alert]')).toBeNull();
    expect(page.querySelector('a, img, iframe, form[action]')).toBeNull();
  });

  it.each(['', 'Keys', 'toString', '<b>keys</b>'])('refuses the section "%s"', async (section) => {
    const page = await show(section);
    expect(page.querySelector('h1')).toBeNull();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('Esta pantalla no existe');
    expect(page.querySelector('b')).toBeNull();
  });
});
