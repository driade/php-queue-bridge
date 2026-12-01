<?php

namespace App\Jobs;

final class FormatoHeredado implements \Serializable
{
    public function __construct(public int $id) {}

    public function serialize(): string
    {
        return "v1:{$this->id}";
    }

    public function unserialize(string $data): void
    {
        if (!preg_match('/^v1:([0-9]+)$/D', $data, $matches)) {
            throw new \UnexpectedValueException('Formato heredado inválido');
        }
        $this->id = (int) $matches[1];
    }
}
