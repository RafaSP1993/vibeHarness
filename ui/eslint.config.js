// @ts-check
const angular = require('angular-eslint');
const tseslint = require('typescript-eslint');

const NO_HTML = 'Text never becomes HTML. Use <app-safe-text>, or bind `textContent`.';

module.exports = tseslint.config(
  { ignores: ['src/app/generated/**'] },
  {
    files: ['**/*.ts'],
    extends: [
      ...tseslint.configs.strict,
      ...tseslint.configs.stylistic,
      ...angular.configs.tsRecommended,
    ],
    processor: angular.processInlineTemplates,
    rules: {
      '@typescript-eslint/no-extraneous-class': ['error', { allowWithDecorator: true }],
      'no-restricted-syntax': [
        'error',
        {
          selector:
            ':matches(MemberExpression > Identifier.property, MemberExpression > Literal.property, Property > Identifier.key, Property > Literal.key)' +
            ':matches([name=/^(inner|outer)HTML$|^(insertAdjacentHTML|srcdoc|bypassSecurityTrust.*)$/], [value=/^\\[?((inner|outer)HTML|insertAdjacentHTML|srcdoc|bypassSecurityTrust.*)\\]?$/])',
          message: NO_HTML,
        },
      ],
    },
  },
  {
    files: ['**/*.html'],
    extends: [...angular.configs.templateRecommended, ...angular.configs.templateAccessibility],
    rules: {
      'no-restricted-syntax': [
        'error',
        {
          selector: ':matches(BoundAttribute, TextAttribute)[name=/^((inner|outer)HTML|srcdoc)$/i]',
          message: NO_HTML,
        },
      ],
    },
  },
);
