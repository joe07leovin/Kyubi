# Data dictionary: {{ md site.name }}

{{#each schemas as t}}## {{ md t.name }}

| Field | Type |
| --- | --- |
{{#each t.fields as f}}| {{ md f.name }} | {{#if f.reference}}refers to {{/if}}{{ md f.kind }} |
{{/each}}
{{/each}}
