import type { ProviderKey } from '../../generated/ProviderKey';
import { settle } from '../../chat/testing';
import { button, expectAccessible, field, refusal, render } from '../../testing';
import { KeysComponent } from './keys.component';

describe('KeysComponent', () => {
  let keys: ProviderKey[];
  const providerKeys = vi.fn(() => Promise.resolve(keys));
  const setProviderKey = vi.fn(() => Promise.resolve());
  const deleteProviderKey = vi.fn(() => Promise.resolve());
  const openPrivacyPanel = vi.fn(() => Promise.resolve());
  const domains = vi.fn(() =>
    Promise.resolve(['one', 'two', 'three'].map((id) => ({ project_id: id, name: id, hosts: [] }))),
  );
  const projectProviders = vi.fn((id: string) =>
    Promise.resolve({
      project_id: id,
      allowed: id === 'three' ? ['openai'] : ['mistral'],
      fallback: 'm',
      version: 4,
      models: [],
    }),
  );
  const saveProjectProviders = vi.fn((id: string) => projectProviders(id));
  const show = () =>
    render(KeysComponent, {
      providerKeys,
      setProviderKey,
      deleteProviderKey,
      openPrivacyPanel,
      domains,
      projectProviders,
      saveProjectProviders,
    });

  beforeEach(() => {
    vi.clearAllMocks();
    keys = [{ provider: 'mistral', host: 'api.mistral.ai', state: 'missing' }];
  });

  it.each([
    ['missing', 'Sin clave', false],
    ['saved', 'Clave guardada', true],
    ['unreadable', 'no se puede leer', true],
  ] as const)('shows the state %s', async (state, text, deletes) => {
    keys[0].state = state;
    const { page } = await show();
    expect(page.textContent).toContain('Mistral');
    expect(page.textContent).toContain(text);
    expect(page.textContent.includes('Borrar clave')).toBe(deletes);
  });

  it('explains what Mistral does with the messages', async () => {
    const { page, fixture } = await show();
    expect(page.textContent).toContain('puede guardar tus mensajes');
    button(page, 'admin.mistral.ai').click();
    await fixture.whenStable();
    expect(openPrivacyPanel).toHaveBeenCalledExactlyOnceWith('mistral');
    openPrivacyPanel.mockRejectedValueOnce(refusal('link_not_opened'));
    button(page, 'admin.mistral.ai').click();
    await fixture.whenStable();
    expect(page.querySelector('[role=alert]')?.textContent).toContain('enlace');
  });

  it.each([
    ['anthropic', 'aparte de tu suscripción a Claude', 'platform.claude.com'],
    ['openai', 'aparte de ChatGPT', 'platform.openai.com'],
    ['gemini', 'nivel gratuito', 'aistudio.google.com'],
  ])('explains what %s does', async (provider, text, panel) => {
    keys[0].provider = provider;
    const { page, fixture } = await show();
    expect(page.textContent).toContain(text);
    expect(page.textContent).not.toContain('admin.mistral.ai');
    button(page, panel).click();
    await fixture.whenStable();
    expect(openPrivacyPanel).toHaveBeenCalledExactlyOnceWith(provider);
  });

  it('offers to allow the provider project by project, with none marked', async () => {
    keys[0].provider = 'openai';
    const { page, fixture } = await show();
    button(page, 'Guardar clave').click();
    await settle();
    await fixture.whenStable();
    const boxes = page.querySelectorAll<HTMLInputElement>('.alert-info input');
    // The third one already allows it.
    expect([...boxes].map((box) => [box.id, box.checked])).toEqual([
      ['allow-one', false],
      ['allow-two', false],
    ]);
    await expectAccessible(page);
    boxes[1].click();
    button(page, 'Permitir en los marcados').click();
    await settle();
    await fixture.whenStable();
    expect(saveProjectProviders.mock.calls).toEqual([['two', 4, ['mistral', 'openai'], 'm']]);
    expect(page.querySelector('.alert-info')).toBeNull();
    expect(page.querySelector('[role=status]')?.textContent).toContain('ya pueden usar OpenAI');
  });

  it('hides the key and forgets it after saving', async () => {
    const { page, fixture } = await show();
    const key = field(page, 'Clave');
    expect([key.type, key.value, key.autocomplete]).toEqual(['password', '', 'off']);
    expect(field(page, 'Dirección').value).toBe('api.mistral.ai');
    key.value = 'INVENTED-KEY';
    keys = [{ ...keys[0], state: 'saved' }];
    button(page, 'Guardar clave').click();
    expect(key.value).toBe('');
    await fixture.whenStable();
    expect(setProviderKey.mock.calls).toEqual([['mistral', 'api.mistral.ai', 'INVENTED-KEY']]);
    expect(page.querySelector('[role=status]')?.textContent).toContain('Clave guardada');
    expect(new XMLSerializer().serializeToString(page)).not.toContain('INVENTED-KEY');
  });

  it('forgets the key when it is refused too', async () => {
    const { page, fixture } = await show();
    setProviderKey.mockRejectedValueOnce(refusal('validation_failed'));
    field(page, 'Clave').value = 'INVENTED-KEY';
    button(page, 'Guardar clave').click();
    await fixture.whenStable();
    expect(field(page, 'Clave').value).toBe('');
    expect(page.querySelector('[role=alert]')?.textContent).toContain('no es válido');
    expect(page.querySelector('[role=status]')).toBeNull();
    expect(providerKeys).toHaveBeenCalledTimes(2);
  });

  it('deletes a key', async () => {
    keys[0].state = 'saved';
    const { page, fixture } = await show();
    button(page, 'Borrar clave').click();
    await fixture.whenStable();
    expect(deleteProviderKey.mock.calls).toEqual([['mistral']]);
    expect(providerKeys).toHaveBeenCalledTimes(2);
  });
});
