<?php

namespace App\Jobs;

final class EsquemaMiniatura implements \Illuminate\Contracts\Queue\ShouldQueue
{
    public function __construct(
        private int $idImagen,
        public ?string $calidad = 'alta',
    ) {}

    public function __serialize(): array
    {
        $state = ['idImagen' => $this->idImagen, 'calidad' => $this->calidad];

        return match ($this->idImagen) {
            44 => [...$state, 'imagenId' => 999],
            45 => [...$state, 'imagenId' => 45],
            default => $state,
        };
    }
}
