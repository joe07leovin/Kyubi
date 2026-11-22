variable "region" {
  type        = string
  description = "AWS region of the run."
}

variable "run_id" {
  type        = string
  description = "The harness run id: tags every resource and names them."
  validation {
    condition     = can(regex("^[a-z0-9][a-z0-9-]{2,30}$", var.run_id))
    error_message = "run_id is 3 to 31 lowercase letters, digits and hyphens."
  }
}

variable "operator_cidr" {
  type        = string
  description = "The operator's own address (a /32 or a small range): the only place SSH and the admin calls come from."
  validation {
    condition     = can(cidrhost(var.operator_cidr, 0)) && tonumber(split("/", var.operator_cidr)[1]) >= 24
    error_message = "operator_cidr must be one address or a small range (/24 or narrower), never the whole internet."
  }
}

variable "ssh_public_key" {
  type        = string
  description = "The run's own SSH public key (made per run by the harness)."
}

variable "central_instance_type" {
  type        = string
  description = "Instance type of the k3s node running Nexo."
}

variable "site_instance_type" {
  type        = string
  description = "Instance type of each plant box."
}

variable "sites" {
  type        = list(string)
  description = "The plant boxes' names."
  validation {
    condition     = length(var.sites) >= 1 && length(var.sites) <= 8 && alltrue([for s in var.sites : can(regex("^[a-z][a-z0-9-]{0,30}$", s))])
    error_message = "1 to 8 sites, each a short lowercase name."
  }
}

variable "k3s_version" {
  type        = string
  description = "The exact k3s release installed on the central node."
}

variable "lifetime_minutes" {
  type        = number
  description = "Each instance shuts itself down and is terminated after this long, even if the harness never returns."
  validation {
    condition     = var.lifetime_minutes >= 30 && var.lifetime_minutes <= 720
    error_message = "lifetime_minutes is 30 to 720."
  }
}

variable "volume_gb" {
  type        = number
  description = "Root volume size of each instance."
}

variable "vpc_cidr" {
  type        = string
  description = "The run's private network."
}

variable "nexo_port" {
  type        = number
  description = "The port the sites call Nexo on."
}
