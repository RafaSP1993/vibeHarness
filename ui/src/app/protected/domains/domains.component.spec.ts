import type { ProjectDomains } from '../../generated/ProjectDomains';
import { button, field, refusal, render } from '../../testing';
import { DomainsComponent } from './domains.component';

describe('DomainsComponent', () => {
  let projects: ProjectDomains[];
  const domains = vi.fn(() => Promise.resolve(projects));
  const saveDomains = vi.fn(() => Promise.resolve());
  const show = () => render(DomainsComponent, { domains, saveDomains });
  const names = (page: HTMLElement) =>
    [...page.querySelectorAll('li code')].map((name) => name.textContent);

  beforeEach(() => {
    vi.clearAllMocks();
    projects = [{ project_id: 'p1', name: 'Personal', hosts: ['a.com', 'b.com'] }];
  });

  it('shows the sites of each project', async () => {
    projects.push({ project_id: 'p2', name: '<b>Other</b>', hosts: [] });
    const { page } = await show();
    expect(names(page)).toEqual(['a.com', 'b.com']);
    expect([...page.querySelectorAll('h2')].map((name) => name.textContent)).toEqual([
      'Personal',
      '<b>Other</b>',
    ]);
    expect(page.textContent).toContain('Ningún sitio');
  });

  it('adds and removes a site', async () => {
    const { page, fixture } = await show();
    field(page, 'Añadir').value = ' c.com ';
    projects = [{ ...projects[0], hosts: ['a.com', 'b.com', 'c.com'] }];
    button(page, 'Añadir').click();
    await fixture.whenStable();
    expect(saveDomains.mock.calls).toEqual([['p1', ['a.com', 'b.com', 'c.com']]]);
    expect(names(page)).toEqual(['a.com', 'b.com', 'c.com']);
    expect(field(page, 'Añadir').value).toBe('');

    page.querySelector<HTMLButtonElement>('[aria-label="Quitar a.com"]')?.click();
    await fixture.whenStable();
    expect(saveDomains.mock.lastCall).toEqual(['p1', ['b.com', 'c.com']]);
  });

  it('keeps what was written when it is refused', async () => {
    const { page, fixture } = await show();
    saveDomains.mockRejectedValueOnce(refusal('validation_failed'));
    field(page, 'Añadir').value = '*.com';
    button(page, 'Añadir').click();
    await fixture.whenStable();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('no es válido');
    expect(field(page, 'Añadir').value).toBe('*.com');
  });
});
