// Package passkey implements clean-room WebAuthn Level 2 (FIDO2) passkey registration
// and passwordless sign-in verification with zero external dependencies.
package passkey

import (
	"encoding/binary"
	"errors"
	"fmt"
	"math"
)

const (
	cborMaxDepth = 16
	cborMaxItems = 256
)

var errInvalidCBOR = errors.New("invalid CBOR encoding")

type cborDecoder struct {
	data []byte
	pos  int
}

func decodeCBOR(data []byte) (any, int, error) {
	d := &cborDecoder{data: data}
	v, err := d.readValue(0)
	if err != nil {
		return nil, 0, err
	}
	return v, d.pos, nil
}

func (d *cborDecoder) readByte() (byte, error) {
	if d.pos >= len(d.data) {
		return 0, errInvalidCBOR
	}
	b := d.data[d.pos]
	d.pos++
	return b, nil
}

func (d *cborDecoder) readBytes(n int) ([]byte, error) {
	if n < 0 || d.pos+n > len(d.data) {
		return nil, errInvalidCBOR
	}
	out := make([]byte, n)
	copy(out, d.data[d.pos:d.pos+n])
	d.pos += n
	return out, nil
}

func (d *cborDecoder) readUint(ai byte) (uint64, error) {
	switch {
	case ai < 24:
		return uint64(ai), nil
	case ai == 24:
		b, err := d.readByte()
		return uint64(b), err
	case ai == 25:
		bs, err := d.readBytes(2)
		if err != nil {
			return 0, err
		}
		return uint64(binary.BigEndian.Uint16(bs)), nil
	case ai == 26:
		bs, err := d.readBytes(4)
		if err != nil {
			return 0, err
		}
		return uint64(binary.BigEndian.Uint32(bs)), nil
	case ai == 27:
		bs, err := d.readBytes(8)
		if err != nil {
			return 0, err
		}
		return binary.BigEndian.Uint64(bs), nil
	default:
		return 0, errInvalidCBOR
	}
}

func (d *cborDecoder) readValue(depth int) (any, error) {
	if depth > cborMaxDepth {
		return nil, errInvalidCBOR
	}
	ib, err := d.readByte()
	if err != nil {
		return nil, err
	}
	major := ib >> 5
	ai := ib & 0x1f

	switch major {
	case 0: // unsigned integer
		u, err := d.readUint(ai)
		if err != nil {
			return nil, err
		}
		if u > math.MaxInt64 {
			return u, nil
		}
		return int64(u), nil
	case 1: // negative integer (-1 - u)
		u, err := d.readUint(ai)
		if err != nil {
			return nil, err
		}
		if u > math.MaxInt64 {
			return nil, errInvalidCBOR
		}
		return -1 - int64(u), nil
	case 2: // byte string
		n, err := d.readUint(ai)
		if err != nil || n > uint64(len(d.data)-d.pos) {
			return nil, errInvalidCBOR
		}
		return d.readBytes(int(n))
	case 3: // UTF-8 text string
		n, err := d.readUint(ai)
		if err != nil || n > uint64(len(d.data)-d.pos) {
			return nil, errInvalidCBOR
		}
		bs, err := d.readBytes(int(n))
		if err != nil {
			return nil, err
		}
		return string(bs), nil
	case 4: // array
		n, err := d.readUint(ai)
		if err != nil || n > cborMaxItems {
			return nil, errInvalidCBOR
		}
		arr := make([]any, 0, int(n))
		for range int(n) {
			el, err := d.readValue(depth + 1)
			if err != nil {
				return nil, err
			}
			arr = append(arr, el)
		}
		return arr, nil
	case 5: // map
		n, err := d.readUint(ai)
		if err != nil || n > cborMaxItems {
			return nil, errInvalidCBOR
		}
		m := make(map[any]any, int(n))
		for range int(n) {
			k, err := d.readValue(depth + 1)
			if err != nil {
				return nil, err
			}
			v, err := d.readValue(depth + 1)
			if err != nil {
				return nil, err
			}
			switch kt := k.(type) {
			case string, int64, uint64:
				m[kt] = v
			default:
				m[fmt.Sprintf("%v", kt)] = v
			}
		}
		return m, nil
	case 6: // semantic tag: skip tag number, read inner item
		if _, err := d.readUint(ai); err != nil {
			return nil, err
		}
		return d.readValue(depth + 1)
	case 7: // simple values / floats
		switch ai {
		case 20:
			return false, nil
		case 21:
			return true, nil
		case 22, 23:
			return nil, nil
		case 24:
			_, err := d.readByte()
			return nil, err
		case 25:
			_, err := d.readBytes(2)
			return nil, err
		case 26:
			_, err := d.readBytes(4)
			return nil, err
		case 27:
			_, err := d.readBytes(8)
			return nil, err
		default:
			return nil, errInvalidCBOR
		}
	default:
		return nil, errInvalidCBOR
	}
}
