#!/bin/sh
# Seed the local Firestore emulator with a small data set that exercises every value type and every
# empty-looking value. Safe to run again: each document is replaced.
#   dev/seed.sh [host:port] [project]
set -eu
HOST="${1:-127.0.0.1:8686}"
PROJECT="${2:-demo-emberfield}"
BASE="http://${HOST}/v1/projects/${PROJECT}/databases/(default)/documents"

put() {
  curl -sS -g --fail -o /dev/null -X PATCH \
    -H 'Authorization: Bearer owner' -H 'Content-Type: application/json' \
    "${BASE}/$1" -d "$2"
}

put orders/ord_91B7D '{"fields":{"status":{"stringValue":"paid"},"total":{"doubleValue":1249},"sequence":{"integerValue":"9223372036854775807"},"notes":{"nullValue":null},"a.b":{"stringValue":"dot"},"updatedAt":{"timestampValue":"2026-12-22T18:22:04.123456789Z"}}}'
put orders/ord_91B7D/items/i1 '{"fields":{"sku":{"stringValue":"x"}}}'
put orders/ord_81F2C '{"fields":{"status":{"stringValue":"paid"},"total":{"doubleValue":849.5},"customerId":{"stringValue":"cust_2A11"},"updatedAt":{"timestampValue":"2026-12-22T17:53:18Z"},"items":{"arrayValue":{"values":[{"mapValue":{"fields":{"sku":{"stringValue":"kb-01"},"qty":{"integerValue":"2"}}}},{"mapValue":{"fields":{"sku":{"stringValue":"ms-07"},"qty":{"integerValue":"1"}}}}]}},"metadata":{"mapValue":{"fields":{"source":{"stringValue":"web"},"campaign":{"nullValue":null}}}}}}'
put orders/ord_7A31E '{"fields":{"status":{"stringValue":"pending"},"total":{"integerValue":"459"},"customerId":{"stringValue":""},"gift":{"booleanValue":false},"updatedAt":{"timestampValue":"2026-12-22T16:42:51Z"},"items":{"arrayValue":{}},"metadata":{"mapValue":{}}}}'
put orders/ord_6C90F '{"fields":{"status":{"nullValue":null},"total":{"doubleValue":0},"gift":{"booleanValue":true},"shipTo":{"geoPointValue":{"latitude":34.0522,"longitude":-118.2437}},"customer":{"referenceValue":"projects/'"${PROJECT}"'/databases/(default)/documents/customers/c1"},"receipt":{"bytesValue":"AAECAwQ="},"embedding":{"mapValue":{"fields":{"__type__":{"stringValue":"__vector__"},"value":{"arrayValue":{"values":[{"doubleValue":0.25},{"doubleValue":-1.5},{"doubleValue":3}]}}}}}}}'
put orders/ord_47B9C '{"fields":{"status":{"stringValue":"paid"},"total":{"doubleValue":"NaN"},"sequence":{"integerValue":"0"}}}'
put customers/c1 '{"fields":{"name":{"stringValue":"Ada Example"},"tier":{"stringValue":"gold"}}}'
put customers/c1/addresses/a1 '{"fields":{"zip":{"stringValue":"1"}}}'
put products/p1 '{"fields":{"title":{"stringValue":"Keyboard"},"price":{"integerValue":"12900"}}}'
echo "seeded ${PROJECT} on ${HOST}"
