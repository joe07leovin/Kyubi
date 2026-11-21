# Kyubi for {{ site }}: what the site's network and certificates must provide, as a Terraform
# module with no cloud provider of its own. Rendered by `kyubi deploy plan` from plan.json.
# The site's own modules read these outputs to open ports and issue certificates.
terraform {
  required_version = ">= 1.4"
}

locals {
  site   = {{ site }}
  edge   = {{ edge }}
  # Kyubi reaches each source and output; starters are reached by people on the site.
  rules = [
{{#each sources as s}}{{#if s.port}}    { name = "kyubi-to-{{ id s.name }}", direction = "out", host = {{ s.host }}, port = {{ num s.port }}, protocol = "tcp", why = "Kyubi reads {{ id s.name }}" },
{{/if}}{{/each}}{{#each outputs as o}}{{#if o.port}}    { name = "kyubi-to-{{ id o.name }}", direction = "out", host = {{ o.host }}, port = {{ num o.port }}, protocol = "tcp", why = "Kyubi sends to {{ id o.name }}" },
{{/if}}{{/each}}{{#each starters as st}}{{#if st.publish}}    { name = "people-to-{{ id st.name }}", direction = "in", host = "", port = {{ num st.port }}, protocol = "tcp", why = {{ st.title }} },
{{/if}}{{/each}}  ]
  certificates = [{{ edge }}{{#each starters as st}}, "{{ id st.name }}"{{/each}}]
}

# One record per rule, so a plan shows each port the site opens.
resource "terraform_data" "rule" {
  for_each = { for r in local.rules : r.name => r }
  input    = each.value
}

output "firewall_rules" {
  value = local.rules
}

output "certificate_requests" {
  value = local.certificates
}
