# The harness's AWS layout: one VPC, one public subnet, Nexo on k3s and two plant boxes.
# State is local to the run's evidence folder; nothing here is shared between runs.
terraform {
  required_version = ">= 1.9.0, < 2.0.0"
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "5.80.0"
    }
  }
}

provider "aws" {
  region = var.region
  # Every resource carries the run id, so a run that was cut short can be found and removed.
  default_tags {
    tags = {
      "kyubi-harness" = var.run_id
      "kyubi-purpose" = "disposable end-to-end test"
    }
  }
}
