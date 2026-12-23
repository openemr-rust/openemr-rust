// The run's setup and teardown remove the site's keys (see database.ts).
import { removeKeys } from "./database.ts";

export default function () {
  removeKeys();
}
