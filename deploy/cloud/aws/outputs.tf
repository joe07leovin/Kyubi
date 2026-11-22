output "central" {
  description = "Nexo's node: its public address (the sites call it; SSH for the harness)."
  value       = aws_instance.central.public_ip
}

output "sites" {
  description = "Each plant box's fixed public address."
  value       = { for name, eip in aws_eip.site : name => eip.public_ip }
}

output "ssh_user" {
  description = "The login of the Ubuntu images."
  value       = "ubuntu"
}
