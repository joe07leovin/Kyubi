import stylelint from 'stylelint';

const interactive = ['button', 'a[href]', 'summary', 'input', 'select', 'textarea'];
const focusRule = 'kyubi/interactive-focus';
const motionRule = 'kyubi/motion';
const plugins = [
  stylelint.createPlugin(focusRule, (controls) => (root, result) => {
    if (root.source.input.file?.endsWith('app.css') !== true) { return; }
    const covered = new Set();
    root.walkRules((rule) => {
      if (!rule.selector.includes(':focus-visible') || !rule.nodes.some((node) => node.type === 'decl' && node.prop === 'outline' && node.value !== 'none')) { return; }
      for (const control of controls) { if (rule.selector.includes(control)) { covered.add(control); } }
    });
    for (const control of controls) {
      if (!covered.has(control)) { stylelint.utils.report({ ruleName: focusRule, result, node: root, message: `Missing shared focus-visible outline for ${control}` }); }
    }
  }),
  stylelint.createPlugin(motionRule, () => (root, result) => {
    root.walkDecls((declaration) => {
      const invalidTransition = declaration.prop === 'transition' && declaration.value.split(',').some((part) => !/^(transform|opacity)\s/.test(part.trim()));
      const invalidProperty = declaration.prop === 'transition-property' && declaration.value.split(',').some((part) => !['transform', 'opacity', 'none'].includes(part.trim()));
      let parent = declaration.parent;
      while (parent && parent.type !== 'atrule') { parent = parent.parent; }
      const invalidKeyframe = parent?.name.endsWith('keyframes') && !['transform', 'opacity'].includes(declaration.prop);
      if (invalidTransition || invalidProperty || invalidKeyframe) { stylelint.utils.report({ ruleName: motionRule, result, node: declaration, message: 'Motion may change transform and opacity only' }); }
    });
  }),
];

export default {
  plugins,
  rules: {
    'color-no-hex': true,
    'color-named': 'never',
    'function-disallowed-list': ['rgb', 'rgba', 'hsl', 'hsla', 'oklch', 'color-mix'],
    'unit-disallowed-list': ['px'],
    [focusRule]: interactive,
    [motionRule]: true,
  },
  overrides: [{ files: ['src/styles/tokens.css'], rules: { 'color-no-hex': null, 'color-named': null, 'function-disallowed-list': null, 'unit-disallowed-list': null } }],
};
