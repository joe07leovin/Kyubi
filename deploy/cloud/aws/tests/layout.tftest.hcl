# The layout planned against a mocked AWS (no account, no network): its guards hold.
mock_provider "aws" {
  mock_data "aws_ami" {
    defaults = { id = "ami-0123456789abcdef0" }
  }
  mock_data "aws_availability_zones" {
    defaults = { names = ["eu-central-1a"] }
  }
  mock_resource "aws_eip" {
    defaults = { public_ip = "198.51.100.10" }
  }
}

variables {
  region                = "eu-central-1"
  run_id                = "run-0001"
  operator_cidr         = "203.0.113.7/32"
  ssh_public_key        = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIK0wmN/Cr3JXqmLW7u+g9pTh+wyqDHpSQEQQ5SEm5wN8 run"
  central_instance_type = "t3.medium"
  site_instance_type    = "t3.small"
  sites                 = ["site-a", "site-b"]
  k3s_version           = "v1.31.4+k3s1"
  lifetime_minutes      = 120
  volume_gb             = 20
  vpc_cidr              = "10.42.0.0/16"
  nexo_port             = 443
}

run "every_instance_ends_itself_and_keeps_its_disk_encrypted" {
  command = plan
  assert {
    condition     = aws_instance.central.instance_initiated_shutdown_behavior == "terminate" && alltrue([for s in aws_instance.site : s.instance_initiated_shutdown_behavior == "terminate"])
    error_message = "an instance would outlive the run"
  }
  assert {
    condition     = strcontains(aws_instance.central.user_data, "shutdown -h +120") && alltrue([for s in aws_instance.site : strcontains(s.user_data, "shutdown -h +120")])
    error_message = "the lifetime guard is missing from a user data"
  }
  assert {
    condition     = aws_instance.central.root_block_device[0].encrypted && alltrue([for s in aws_instance.site : s.root_block_device[0].encrypted])
    error_message = "a disk is not encrypted"
  }
  assert {
    condition     = aws_instance.central.metadata_options[0].http_tokens == "required"
    error_message = "IMDSv1 is allowed"
  }
  assert {
    condition     = strcontains(aws_instance.central.user_data, "INSTALL_K3S_VERSION='v1.31.4+k3s1'")
    error_message = "k3s is not pinned"
  }
  assert {
    condition     = length(aws_instance.site) == 2
    error_message = "not one instance per site"
  }
}

run "nexo_admits_the_sites_and_the_operator_and_a_site_admits_only_ssh_from_the_operator" {
  command = plan
  assert {
    condition     = aws_vpc_security_group_ingress_rule.central_link_operator.cidr_ipv4 == "203.0.113.7/32" && aws_vpc_security_group_ingress_rule.central_ssh.cidr_ipv4 == "203.0.113.7/32"
    error_message = "Nexo admits someone other than the operator"
  }
  assert {
    condition     = length(aws_vpc_security_group_ingress_rule.central_link_site) == 2
    error_message = "not one link rule per site"
  }
  assert {
    condition     = aws_vpc_security_group_ingress_rule.site_ssh.from_port == 22 && aws_vpc_security_group_ingress_rule.site_ssh.cidr_ipv4 == "203.0.113.7/32"
    error_message = "a site admits more than SSH from the operator"
  }
}

run "the_whole_internet_is_never_the_operator" {
  command = plan
  variables {
    operator_cidr = "0.0.0.0/0"
  }
  expect_failures = [var.operator_cidr]
}

run "a_run_without_a_lifetime_limit_is_refused" {
  command = plan
  variables {
    lifetime_minutes = 100000
  }
  expect_failures = [var.lifetime_minutes]
}
