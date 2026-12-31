"""Deploy a single Fly tuner without sharing a public UDP port during overlap."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile
import tomllib

CONFIG = Path("fly/tuner/fly.toml")


def check_port(config):
    port = int(config["env"]["UDPMUXPORT"])
    services = config["services"]
    if (len(services) != 1 or services[0]["protocol"] != "udp"
            or services[0]["internal_port"] != port
            or services[0]["ports"] != [{"port": port}]):
        raise ValueError("Expected one UDP service matching UDPMUXPORT")
    return port


def render(source, machines):
    config = tomllib.loads(source)
    primary = check_port(config)
    if config["deploy"]["strategy"] != "bluegreen" or not 1 <= primary < 65535:
        raise ValueError("Handoff requires bluegreen and a consecutive pair of UDP ports")
    if not machines:
        return source
    if len(machines) != 1 or machines[0]["state"] != "started" or machines[0].get("cordoned"):
        raise ValueError("Expected one running tuner. Check Fly status before retrying.")
    previous = check_port(machines[0]["config"])
    if previous not in (primary, primary + 1):
        raise ValueError("Live tuner is outside the configured UDP port pair")
    if previous != primary:
        return source

    # Change only the advertised ICE port and its matching public UDP service.
    result = re.sub(r'(?m)^(\s*(?:UDPMUXPORT|internal_port|port)\s*=\s*"?)'
                    + str(primary) + r'(?="?(?:\s*#.*)?$)', lambda m: m[1] + str(primary + 1), source)
    config["env"]["UDPMUXPORT"] = str(primary + 1)
    config["services"][0]["internal_port"] = primary + 1
    config["services"][0]["ports"][0]["port"] = primary + 1
    if tomllib.loads(result) != config:
        raise ValueError("Cannot isolate the three UDP port settings")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="select and validate without deploying")
    args = parser.parse_args()
    source = CONFIG.read_text()
    config = tomllib.loads(source)
    if config["env"].get("TUNER_HANDOFF") != "true":
        if not args.check:
            subprocess.run(["fly", "deploy", "-c", CONFIG], check=True)
        return
    status = json.loads(subprocess.check_output(["fly", "status", "-a", config["app"], "--json"]))
    candidate = render(source, status["Machines"])
    print("Replacement tuner UDP port", check_port(tomllib.loads(candidate)), flush=True)
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "fly.toml"
        path.write_text(candidate)
        subprocess.run(["fly", "config", "validate", "--strict", "-c", path], check=True)
        if not args.check:
            subprocess.run(["fly", "deploy", "-c", path, "--ha=false"], check=True)


if __name__ == "__main__":
    main()
