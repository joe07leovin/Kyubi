// The guides named in README.md, enforced: Rules of React (react-hooks), Google TypeScript
// style through typescript-eslint strict and stylistic type-checked rules, accessibility
// (jsx-a11y), every visible word from the strings file (react/jsx-no-literals) and no numbers
// in code (no-magic-numbers) beyond a short reasoned allow-list.
import js from '@eslint/js';
import tseslint from 'typescript-eslint';
import react from 'eslint-plugin-react';
import reactHooks from 'eslint-plugin-react-hooks';
import jsxA11y from 'eslint-plugin-jsx-a11y';
import globals from 'globals';

export default tseslint.config(
  { ignores: ['dist', 'node_modules', 'cypress/screenshots', 'cypress/videos'] },
  js.configs.recommended,
  ...tseslint.configs.strictTypeChecked,
  ...tseslint.configs.stylisticTypeChecked,
  {
    languageOptions: {
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
      globals: { ...globals.browser },
    },
  },
  {
    files: ['**/*.{ts,tsx}'],
    plugins: { react, 'react-hooks': reactHooks, 'jsx-a11y': jsxA11y },
    settings: { react: { version: 'detect' } },
    rules: {
      ...reactHooks.configs.recommended.rules,
      ...jsxA11y.flatConfigs.strict.rules,
      'react/jsx-no-literals': ['error', { noStrings: true, ignoreProps: true, noAttributeStrings: false }],
      'react/jsx-key': 'error',
      'no-restricted-syntax': ['error',
        { selector: 'Literal[value=/\u2014/], TemplateElement[value.raw=/\u2014/]', message: 'Use commas, colons, parentheses or hyphens instead of em dashes.' },
        { selector: 'JSXAttribute[name.name="style"]', message: 'Use shared CSS and central design tokens, never inline styles.' },
      ],
      'react/no-array-index-key': 'error',
      // 0 and 1 are counting, -1 is "not found"; every other number is a setting or a token.
      'no-magic-numbers': ['error', { ignore: [-1, 0, 1], ignoreArrayIndexes: true, ignoreDefaultValues: true, enforceConst: true }],
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/no-non-null-assertion': 'error',
      // `as` only at the checked API boundary (src/api/decode.ts), which turns this off.
      '@typescript-eslint/consistent-type-assertions': ['error', { assertionStyle: 'never' }],
    },
  },
  {
    // One-way imports: a feature never reaches into another feature (from src/features/<f>/,
    // "../<other>/" is another feature); shared parts live in components, api, app and strings.
    files: ['src/features/**/*.{ts,tsx}'],
    rules: {
      'no-restricted-imports': ['error', { patterns: [{ regex: '^\\.\\./[^.]', message: 'Features do not import each other; share through components or api.' }] }],
    },
  },
  {
    // Shared parts never import a feature or the app.
    files: ['src/components/**/*.{ts,tsx}', 'src/api/**/*.ts', 'src/strings/**/*.ts'],
    rules: {
      'no-restricted-imports': ['error', { patterns: [{ regex: '(^|/)(features|app)/', message: 'Shared parts do not import features or the app.' }] }],
    },
  },
  {
    files: ['src/api/decode.ts'],
    rules: { '@typescript-eslint/consistent-type-assertions': ['error', { assertionStyle: 'as', objectLiteralTypeAssertions: 'never' }] },
  },
  {
    files: ['**/*.test.{ts,tsx}', 'src/test/**', 'cypress/**', 'tools/**', '*.config.{ts,js}'],
    rules: { 'no-magic-numbers': 'off', 'react/jsx-no-literals': 'off' },
  },
  {
    files: ['*.config.{js,mjs}'],
    ...tseslint.configs.disableTypeChecked,
  },
);
