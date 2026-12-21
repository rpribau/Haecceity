import { double } from "./lib";
import _ from "lodash";

interface Options {
  verbose: boolean;
}

export class App {
  run(opts: Options): number {
    return double(start());
  }
}

function start(): number {
  return 1;
}
