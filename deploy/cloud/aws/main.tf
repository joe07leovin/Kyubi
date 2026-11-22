data "aws_availability_zones" "here" {
  state = "available"
}

# Ubuntu 24.04 LTS from Canonical's own account.
data "aws_ami" "ubuntu" {
  most_recent = true
  owners      = ["099720109477"]
  filter {
    name   = "name"
    values = ["ubuntu/images/hvm-ssd-gp3/ubuntu-noble-24.04-amd64-server-*"]
  }
  filter {
    name   = "architecture"
    values = ["x86_64"]
  }
}

resource "aws_vpc" "run" {
  cidr_block           = var.vpc_cidr
  enable_dns_hostnames = true
  tags                 = { Name = "kyubi-${var.run_id}" }
}

resource "aws_internet_gateway" "run" {
  vpc_id = aws_vpc.run.id
}

resource "aws_subnet" "public" {
  vpc_id                  = aws_vpc.run.id
  cidr_block              = cidrsubnet(var.vpc_cidr, 8, 1)
  availability_zone       = data.aws_availability_zones.here.names[0]
  map_public_ip_on_launch = true
}

resource "aws_route_table" "public" {
  vpc_id = aws_vpc.run.id
  route {
    cidr_block = "0.0.0.0/0"
    gateway_id = aws_internet_gateway.run.id
  }
}

resource "aws_route_table_association" "public" {
  subnet_id      = aws_subnet.public.id
  route_table_id = aws_route_table.public.id
}

resource "aws_key_pair" "run" {
  key_name   = "kyubi-${var.run_id}"
  public_key = var.ssh_public_key
}

# The sites' fixed public addresses: Nexo's group admits exactly these.
resource "aws_eip" "site" {
  for_each = toset(var.sites)
  domain   = "vpc"
  tags     = { Name = "kyubi-${var.run_id}-${each.key}" }
}

resource "aws_security_group" "central" {
  name        = "kyubi-${var.run_id}-central"
  description = "Nexo: the link from the sites and the operator; SSH from the operator"
  vpc_id      = aws_vpc.run.id
}

resource "aws_vpc_security_group_ingress_rule" "central_ssh" {
  security_group_id = aws_security_group.central.id
  cidr_ipv4         = var.operator_cidr
  ip_protocol       = "tcp"
  from_port         = 22
  to_port           = 22
}

resource "aws_vpc_security_group_ingress_rule" "central_link_operator" {
  security_group_id = aws_security_group.central.id
  cidr_ipv4         = var.operator_cidr
  ip_protocol       = "tcp"
  from_port         = var.nexo_port
  to_port           = var.nexo_port
}

resource "aws_vpc_security_group_ingress_rule" "central_link_site" {
  for_each          = aws_eip.site
  security_group_id = aws_security_group.central.id
  cidr_ipv4         = "${each.value.public_ip}/32"
  ip_protocol       = "tcp"
  from_port         = var.nexo_port
  to_port           = var.nexo_port
}

resource "aws_vpc_security_group_egress_rule" "central_out" {
  security_group_id = aws_security_group.central.id
  cidr_ipv4         = "0.0.0.0/0"
  ip_protocol       = "-1"
}

# A site only calls out: SSH from the operator is its one way in.
resource "aws_security_group" "site" {
  name        = "kyubi-${var.run_id}-site"
  description = "Plant box: calls out only; SSH from the operator"
  vpc_id      = aws_vpc.run.id
}

resource "aws_vpc_security_group_ingress_rule" "site_ssh" {
  security_group_id = aws_security_group.site.id
  cidr_ipv4         = var.operator_cidr
  ip_protocol       = "tcp"
  from_port         = 22
  to_port           = 22
}

resource "aws_vpc_security_group_egress_rule" "site_out" {
  security_group_id = aws_security_group.site.id
  cidr_ipv4         = "0.0.0.0/0"
  ip_protocol       = "-1"
}

locals {
  # Every instance ends itself after its lifetime, whatever happens to the harness.
  lifetime = "shutdown -h +${var.lifetime_minutes}"
}

resource "aws_instance" "central" {
  ami                                  = data.aws_ami.ubuntu.id
  instance_type                        = var.central_instance_type
  subnet_id                            = aws_subnet.public.id
  vpc_security_group_ids               = [aws_security_group.central.id]
  key_name                             = aws_key_pair.run.key_name
  instance_initiated_shutdown_behavior = "terminate"
  metadata_options {
    http_tokens = "required"
  }
  root_block_device {
    volume_size = var.volume_gb
    volume_type = "gp3"
    encrypted   = true
  }
  user_data = templatefile("${path.module}/central.sh.tftpl", {
    lifetime    = local.lifetime
    k3s_version = var.k3s_version
  })
  tags = { Name = "kyubi-${var.run_id}-central" }
}

resource "aws_instance" "site" {
  for_each                             = toset(var.sites)
  ami                                  = data.aws_ami.ubuntu.id
  instance_type                        = var.site_instance_type
  subnet_id                            = aws_subnet.public.id
  vpc_security_group_ids               = [aws_security_group.site.id]
  key_name                             = aws_key_pair.run.key_name
  instance_initiated_shutdown_behavior = "terminate"
  metadata_options {
    http_tokens = "required"
  }
  root_block_device {
    volume_size = var.volume_gb
    volume_type = "gp3"
    encrypted   = true
  }
  user_data = templatefile("${path.module}/site.sh.tftpl", {
    lifetime = local.lifetime
  })
  tags = { Name = "kyubi-${var.run_id}-${each.key}" }
}

resource "aws_eip_association" "site" {
  for_each      = aws_instance.site
  instance_id   = each.value.id
  allocation_id = aws_eip.site[each.key].id
}
